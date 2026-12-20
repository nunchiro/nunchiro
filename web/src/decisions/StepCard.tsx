// Witnessed Step, Lease and pay hand-off cards (crates/nunchiro-core/src/browser/step.rs), and the "after reading" line
// of every owner card. A Step shows what the app read on the live page (the picture, the control, the fields, the
// address); the bot's own line is set apart. Its yes is held, never a click or Enter: the act cannot be undone. A Lease
// says the core's own sentence. A payment has no yes anywhere: its card sends the owner to the page.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import { sendHands } from '../hands/send';
import type { Key } from '../i18n';
import { call as browserCall, inApp } from '../pane/browser/view/bridge';
import type { Answer } from '../queue/answer';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';

/** A Step or Lease card unanswered this long counts as No (`step::STEP_EXPIRE_MS`). */
export const STEP_EXPIRE_MS = 30 * 60 * 1000;
/** How long the yes is held: the Mac's pointer hold (a phone holds 800 ms). */
export const HOLD_MS = 300;

/** "after reading: web" when the asking session read outside content; nothing when it did not. */
export function AfterReading({ d, t }: { d: Decision; t: T }) {
  if (!d.after_reading) return null;
  return (
    <p className="dc-after" data-after-reading={d.after_reading}>
      {t('card.afterReading', { source: t(`card.source.${d.after_reading}`) })}
    </p>
  );
}

/** The card's answer: one in flight at a time, its refusal shown on the card. */
export function useSend(d: Decision, onAnswer: OnAnswer) {
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  const send = async (answer: Answer, confirmed: boolean) => {
    setErr('');
    setBusy(true);
    try {
      await onAnswer(d, answer, confirmed);
      return true;
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
      return false;
    }
  };
  return { err, busy, send };
}

/** Pressed and held for `HOLD_MS` (pointer, or Space): a click or Enter does nothing, so no quick key accepts it. */
function HoldButton({ label, holding, disabled, onDone }: { label: string; holding: string; disabled: boolean; onDone: () => void }) {
  const [on, setOn] = useState(false);
  const [holdWidth, setHoldWidth] = useState<number | undefined>(undefined);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // Callers must key StepCard by `d.id` so an in-flight hold timer/doneRef never fires for a different decision.
  const doneRef = useRef(onDone);
  doneRef.current = onDone;
  const start = (width?: number) => {
    if (disabled || timer.current) return;
    if (width) setHoldWidth(width);
    setOn(true);
    timer.current = setTimeout(() => ((timer.current = undefined), setOn(false), setHoldWidth(undefined), doneRef.current()), HOLD_MS);
  };
  const stop = () => {
    clearTimeout(timer.current);
    timer.current = undefined;
    setOn(false);
    setHoldWidth(undefined);
  };
  useEffect(() => stop, []);
  useEffect(() => {
    if (!on) return;
    window.addEventListener('blur', stop);
    return () => window.removeEventListener('blur', stop);
  }, [on]);
  const key = (e: KeyboardEvent, down: boolean) => {
    if (e.key !== ' ') return;
    e.preventDefault();
    if (down && !e.repeat) start();
    if (!down) stop();
  };
  return (
    <button
      type="button"
      className={`b y hold${on ? ' on' : ''}`}
      data-act="hold-yes"
      disabled={disabled}
      style={{ ['--hold-ms' as string]: `${HOLD_MS}ms`, ...(holdWidth ? { minWidth: `${holdWidth}px` } : {}) }}
      onPointerDown={(e) => start(e.currentTarget.offsetWidth)}
      onMouseDown={(e) => e.preventDefault()}
      onPointerUp={stop}
      onPointerLeave={stop}
      onPointerCancel={stop}
      onBlur={stop}
      onKeyDown={(e) => key(e, true)}
      onKeyUp={(e) => key(e, false)}
    >
      {on ? holding : label}
    </button>
  );
}

/** The countdown, moved on by its own clock: a quiet core sends no new snapshot. */
export function Expiry({ d, t }: { d: Decision; t: T }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  }, []);
  const left = d.observed_at + STEP_EXPIRE_MS - now;
  return <span className="mc-quiet">{left > 0 ? t('step.expires', { minutes: Math.ceil(left / 60000) }) : t('step.expired')}</span>;
}

/** The Step's picture, read from the core by its hash (the app's crop of the live page); `onShown` once it shows. */
function Shot({ core, sha, t, onShown }: { core: CoreClient; sha: string; t: T; onShown: () => void }) {
  const [url, setUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    core.request({ op: 'step_shot', sha }).then(
      (r) => live && setUrl(`data:image/png;base64,${(r as { png_b64: string }).png_b64}`),
      () => live && setFailed(true),
    );
    return () => void (live = false);
  }, [core, sha]);
  if (failed) return <p className="dc-hint err">{t('step.shotMissing')}</p>;
  return url ? <img className="sc-shot" src={url} alt={t('step.shotAlt')} onLoad={onShown} onError={() => setFailed(true)} /> : null;
}

const HANDS_FIELD_LABELS: Record<string, Key> = {
  Window: 'step.field.window',
  Control: 'step.field.control',
  Option: 'step.field.option',
  Menu: 'step.field.menu',
  Value: 'step.field.value',
};

function Preview({ core, card, t }: { core: CoreClient; card: string; t: T }) {
  const seq = useRef(0);
  const showingUntil = useRef(0);
  const [err, setErr] = useState('');
  const dismiss = () => void sendHands(core, 'hands_step_preview', { card_id: card, show: false }).catch(() => {});
  const hide = () => {
    if (!showingUntil.current) return;
    seq.current++;
    showingUntil.current = 0;
    dismiss();
  };
  const show = () => {
    if (performance.now() < showingUntil.current) return;
    const request = ++seq.current;
    showingUntil.current = Infinity;
    setErr('');
    void sendHands(core, 'hands_step_preview', { card_id: card, show: true }).then(
      () => {
        if (seq.current === request) showingUntil.current = performance.now() + 5000;
        // Leave may have reached the core before it finished arming. Never hide a later hover.
        else if (seq.current === request + 1 && !showingUntil.current) dismiss();
      },
      (e) => {
        if (seq.current !== request) return;
        showingUntil.current = 0;
        setErr(rawError(e));
      },
    );
  };
  useEffect(() => {
    window.addEventListener('blur', hide);
    return () => {
      window.removeEventListener('blur', hide);
      hide();
    };
  }, [core, card]);
  return (
    <>
      <button type="button" className="b sc-preview" data-act="preview" onPointerEnter={show} onFocus={show} onClick={show}
        onPointerLeave={hide} onPointerCancel={hide} onBlur={hide}>
        {t('step.preview')}
      </button>
      <ErrorLine t={t} error={err} className="dc-hint err" />
    </>
  );
}

export function StepCard({ d, core, onAnswer, t }: { d: Decision; core: CoreClient; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  const hands = d.owner?.type === 'step' ? d.owner.hands : undefined;
  const hasShot = d.owner?.type === 'step' && d.owner.shot.length > 0;
  // No yes before the owner sees what it allows (browser Steps wait for the PNG; Hands AX Steps render evidence inline).
  const [shown, setShown] = useState(Boolean(hands) && !hasShot);
  // The owner's choice for next time goes through the window's own call, with the yes it belongs to.
  const [remember, setRemember] = useState(false);
  const [allowing, setAllowing] = useState(false);
  const [refused, setRefused] = useState('');
  const canRemember = hands?.can_remember === true && d.after_reading !== 'web' && d.after_reading !== 'mail';
  // What the chat reads while its card waits takes the box away, also one the owner ticked before that.
  useEffect(() => {
    if (!canRemember) setRemember(false);
  }, [canRemember]);
  if (d.owner?.type !== 'step') return null;
  const { verb, label, fields = [], url, shot, note } = d.owner;
  const action = hands
    ? plain(hands.verb_summary)
    : verb.verb === 'click'
      ? t('step.click', { label: plain(label) })
      : verb.verb === 'press'
        ? t('step.press', { key: plain(verb.key), label: plain(label) })
        : plain(label);
  const title = t('step.title', { action });
  const appDisplay = hands
    ? plain(hands.app_name && hands.app_name.toLowerCase() !== hands.bundle_id.toLowerCase() ? `${hands.app_name} (${hands.bundle_id})` : hands.bundle_id)
    : '';
  const off = busy || allowing;
  const yes = () => {
    if (!remember || !canRemember) return void send({ type: 'allow_once' }, true);
    setRefused('');
    setAllowing(true);
    sendHands(core, 'hands_step_allow', { card_id: d.id, remember: true }).catch((e) => (setRefused(rawError(e)), setAllowing(false)));
  };
  return (
    <div className="deccard hosted mcard sc-card" role="group" aria-label={title} data-item={d.id} data-step={d.owner.space} data-hands={hands ? hands.bundle_id : undefined}>
      <div className="mc-head">
        <b>{title}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      <section className="sc-seen" aria-label={hands ? t('step.handsSeen') : t('step.seen')}>
        {hasShot && <Shot core={core} sha={shot} t={t} onShown={() => setShown(true)} />}
        <p className="sc-url">{hands ? t('step.app', { app: appDisplay }) : t('step.page', { url: plain(url) })}</p>
        {fields.length > 0 && (
          <dl className="sc-fields" aria-label={hands ? t('step.fieldsHands') : t('step.fields')}>
            {fields.map((f, i) => {
              const labelKey = hands ? HANDS_FIELD_LABELS[f.label] : undefined;
              return (
                <div key={i}>
                  <dt>{labelKey ? t(labelKey) : plain(f.label)}</dt>
                  <dd>{plain(f.value)}</dd>
                </div>
              );
            })}
          </dl>
        )}
      </section>
      {note && <p className="sc-bot">{t('step.botSays', { note: plain(note) })}</p>}
      <p className="mc-quiet">{hands ? t('step.handsHoldHint') : t('step.holdHint')}</p>
      {hands && canRemember && (
        <label className="sc-remember">
          <input type="checkbox" checked={remember} disabled={off} onChange={(e) => setRemember(e.target.checked)} />
          <span>
            {t('hands.step.remember', { app: plain(hands.app_name || hands.bundle_id) })}
            <small>{t('hands.step.rememberWhat')}</small>
          </span>
        </label>
      )}
      <ErrorLine t={t} error={refused || err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        {hands && !off && <Preview core={core} card={d.id} t={t} />}
        <HoldButton label={t('step.hold')} holding={t('step.holding')} disabled={off || !shown} onDone={yes} />
        <button type="button" className="b" data-act="no" disabled={off} onClick={() => void send({ type: 'deny' }, false)}>
          {t('step.no')}
        </button>
        <Expiry d={d} t={t} />
      </div>
    </div>
  );
}

export function LeaseCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  if (d.owner?.type !== 'lease') return null;
  const { host, note } = d.owner;
  const title = t('lease.title', { host: plain(host) });
  return (
    <div className="deccard hosted mcard sc-card" role="group" aria-label={title} data-item={d.id} data-lease={d.owner.space}>
      <div className="mc-head">
        <b>{title}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      {/* The core's own sentence. */}
      <p className="sc-what">{plain(d.text)}</p>
      {note && <p className="sc-bot">{t('step.botSays', { note: plain(note) })}</p>}
      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        <button type="button" className="b y" data-act="yes" disabled={busy} onClick={() => void send({ type: 'allow_once' }, true)}>
          {t('lease.yes')}
        </button>
        <button type="button" className="b" data-act="no" disabled={busy} onClick={() => void send({ type: 'deny' }, false)}>
          {t('lease.no')}
        </button>
        <Expiry d={d} t={t} />
      </div>
    </div>
  );
}

export function HandoffCard({ d, core, onAnswer, t }: { d: Decision; core: CoreClient; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  if (d.owner?.type !== 'handoff') return null;
  const { space, host, label, link, hands } = d.owner;
  const title = t('handoff.title', { host: plain(host) });
  const close = async () => {
    const ok = await send({ type: 'deny' }, false);
    if (ok && !hands && inApp()) void browserCall('browser_hand_back', { space, only_handoff: true }).catch(() => {});
  };
  return (
    <div className="deccard hosted mcard sc-card" role="group" aria-label={title} data-item={d.id} data-handoff={d.owner.reason} data-hands={hands ? hands.bundle_id : undefined}>
      <div className="mc-head">
        <b>{title}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      <p className="sc-what">{hands ? t('handoff.handsWhy', { label: plain(label), app: plain(host) }) : t('handoff.why', { label: plain(label) })}</p>
      {link?.startsWith('https://') && (
        <p>
          <a href={link} target="_blank" rel="noopener noreferrer" data-act="open-page">
            {t('handoff.link')}
          </a>
        </p>
      )}
      <p className="mc-quiet">{t('handoff.noYes')}</p>
      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        {hands && !busy && <Preview core={core} card={d.id} t={t} />}
        <button type="button" className="b" data-act="close" disabled={busy} onClick={() => void close()}>
          {t('handoff.close')}
        </button>
      </div>
    </div>
  );
}
