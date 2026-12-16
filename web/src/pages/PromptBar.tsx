// The page's prompt bar: trusted chrome drawn by PageView outside the page's content. It sends only the owner's typed
// words, only on Enter or Send, never by itself and never with page text in it.
import { useState, type FormEvent, type KeyboardEvent } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { PLAIN } from '../plainText';
import { askPage } from './pages';
import { imeKey } from '../keys';

export function PromptBar({ core, t, page, bot }: { core: CoreClient; t: T; page: string; bot: string }) {
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');
  const [sent, setSent] = useState(false);
  const send = async () => {
    const words = text.trim();
    if (!words || busy) return;
    setBusy(true);
    setError('');
    try {
      await askPage(core, page, words);
      setText('');
      setSent(true);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };
  const submit = (e: FormEvent) => (e.preventDefault(), void send());
  const key = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== 'Enter' || e.shiftKey || imeKey(e)) return;
    e.preventDefault();
    void send();
  };
  return (
    <form className="page-ask" data-page-ask onSubmit={submit}>
      <textarea
        {...PLAIN}
        className="page-ask-in"
        rows={2}
        value={text}
        aria-label={t('pages.ask.label', { bot })}
        placeholder={t('pages.ask.label', { bot })}
        onChange={(e) => (setText(e.target.value), setSent(false))}
        onKeyDown={key}
      />
      <button type="submit" className="btn p" data-page-ask-send disabled={busy || !text.trim()} aria-busy={busy || undefined}>
        {t('pages.ask.send')}
      </button>
      <span className="dim" role="status">
        {sent ? t('pages.ask.sent', { bot }) : t('pages.ask.hint')}
      </span>
      <ErrorLine t={t} error={error} className="dim" />
    </form>
  );
}
