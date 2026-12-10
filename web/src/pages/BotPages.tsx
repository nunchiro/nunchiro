// A bot's pages in its detail (Bots view): a press opens the page as a centre tab, as the project notes open.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { listPages, openPage, type PageMeta } from './pages';

export function BotPages({ core, t, bot }: { core: CoreClient; t: T; bot: string }) {
  const [pages, setPages] = useState<PageMeta[] | null>(null);
  const [error, setError] = useState<unknown>('');
  useEffect(() => {
    let live = true;
    listPages(core).then((all) => live && setPages(all.filter((p) => p.bot === bot)), (e) => live && setError(e));
    return () => void (live = false);
  }, [core, bot]);
  return (
    <section className="bot-card" data-bot-pages aria-label={t('pages.title')}>
      <header>{t('pages.title')}</header>
      <ErrorLine t={t} error={error} className="dim" />
      {pages?.length === 0 && <span className="bot-sched dim">{t('pages.none')}</span>}
      {pages?.map((p) => (
        <button type="button" className="bot-sched" key={p.id} data-bot-page-open={p.id} aria-label={t('pages.open', { title: p.title })} onClick={() => openPage(p.id)}>
          <span className="wordcut">{p.title}</span>
          <span className="dim">{p.template}</span>
        </button>
      ))}
    </section>
  );
}
