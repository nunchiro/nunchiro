// The start window when the core refused the task database: all facts first, then one press.
import { useEffect, useState, type ReactNode } from 'react';
import type { T } from '../i18n';

/** `kept`: there is an unreadable file. `begun`: a restore did not end, so something was changed. */
type Facts = { kept: boolean; begun: boolean };
type Copy = Facts & { number: number; at: number };
/** Null: the database opens, so something else stopped the start. */
type Offer = Copy | (Facts & { none: 'copy' | 'space' | 'version' }) | null;

async function app<R>(command: 'store_offer' | 'store_restore', args?: Record<string, unknown>) {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<R>(command, args);
}
const ask = () => ('__TAURI_INTERNALS__' in window ? app<Offer>('store_offer').catch(() => null) : Promise.resolve(null));

const lang = () => document.documentElement.lang || 'en';
/** "2 Jan, 16:40". WebKit puts "at" between day and time, so they join here. */
const moment = (at: number) => {
  const [when, names] = [new Date(at), lang() === 'en' ? 'en-GB' : lang()];
  const day = when.toLocaleDateString(names, { day: 'numeric', month: 'short' });
  const time = when.toLocaleTimeString(names, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  return `${day}${/^(ko|ja|zh)/.test(names) ? '' : ','} ${time}`;
};
const age = (at: number) => {
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000));
  const [n, unit] = minutes < 60 ? ([minutes, 'minute'] as const) : minutes < 48 * 60 ? ([Math.round(minutes / 60), 'hour'] as const) : ([Math.round(minutes / 1440), 'day'] as const);
  return new Intl.RelativeTimeFormat(lang()).format(-n, unit);
};

/** `children`: the card of every other failed start. */
export function StoreRestore({ t, children }: { t: T; children: ReactNode }) {
  const [offer, setOffer] = useState<Offer>(null);
  const [step, setStep] = useState<'offer' | 'work' | 'failed' | 'noSpace'>('offer');
  const [, woke] = useState(0);
  useEffect(() => void ask().then(setOffer), []);
  useEffect(() => {
    const on = () => woke((n) => n + 1); // the age of the copy
    window.addEventListener('focus', on);
    return () => window.removeEventListener('focus', on);
  }, []);
  if (!offer) return children;
  const restore = async (copy: Copy) => {
    setStep('work');
    try {
      await app('store_restore', { number: copy.number });
      location.reload();
    } catch {
      const now = await ask();
      const full = !!now && 'none' in now && now.none === 'space';
      setOffer(full ? { ...copy, kept: now.kept, begun: now.begun } : now);
      setStep(full ? 'noSpace' : 'failed');
    }
  };
  const retry = (
    <button type="button" className="btn" onClick={() => location.reload()}>
      {t('browserPane.retry')}
    </button>
  );
  const stopped = t(offer.begun ? 'storeRestore.stoppedHalf' : 'storeRestore.stopped');
  if ('none' in offer) {
    const none = offer.kept ? 'storeRestore.none' : 'storeRestore.noneNoFile';
    return (
      <div className="bfail bfail-store" role="alert" data-state={offer.none}>
        <div className="bfail-title">{t(offer.none === 'version' ? 'storeRestore.version' : 'storeRestore.title')}</div>
        <div className="bfail-note">{stopped}</div>
        <div className="bfail-copy">{t(({ copy: none, space: 'storeRestore.space', version: 'storeRestore.versionNote' } as const)[offer.none])}</div>
        <div className="bfail-acts">{retry}</div>
      </div>
    );
  }
  const date = moment(offer.at);
  if (step === 'work')
    return (
      <div className="bfail bfail-store" role="status" data-state="work">
        <div className="bfail-title">{t('storeRestore.working', { date })}</div>
        <div className="bfail-note">{t('storeRestore.workingNote')}</div>
        <div className="bfail-acts">
          <button type="button" className="btn" disabled>
            {t('storeRestore.workingPress')}
          </button>
        </div>
      </div>
    );
  return (
    <div className="bfail bfail-store" role="alert" data-state={step}>
      <div className="bfail-title">{t(step === 'offer' ? 'storeRestore.title' : 'storeRestore.failed')}</div>
      {step !== 'failed' && <div className="bfail-note">{step === 'offer' ? stopped : t('storeRestore.noSpace')}</div>}
      <dl className="bfail-facts">
        <dt>{t('storeRestore.last')}</dt>
        <dd>
          <b>{date}</b> {t('storeRestore.lastAt', { age: age(offer.at) })}
        </dd>
        <dt>{t('storeRestore.lost')}</dt>
        <dd>{t('storeRestore.lostWhat')}</dd>
        <dt>{t('storeRestore.kept')}</dt>
        <dd>{t(offer.kept ? 'storeRestore.keptWhat' : 'storeRestore.keptNoFile')}</dd>
        <dt>{t('storeRestore.held')}</dt>
        <dd>{t('storeRestore.heldWhat')}</dd>
      </dl>
      <div className="bfail-acts">
        <button type="button" className="btn p" onClick={() => void restore(offer)}>
          {t('storeRestore.press', { date })}
        </button>
        {retry}
      </div>
    </div>
  );
}
