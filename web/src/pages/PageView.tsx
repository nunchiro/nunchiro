// One page in a centre tab: its head, the change chips from page.json, the template, and the prompt bar outside it.
import { useEffect, useState } from 'react';
import { ErrorLine } from '../errors';
import { useTeamNow } from '../lead/lead';
import { placeOfCard } from '../tree/decisions';
import { getPage, type PageView as Page, type PageTemplate } from './pages';
import { PromptBar } from './PromptBar';
import { BriefPage, FleetPage, ListPage, LoopsPage, ReportPage, SpendPage, type PageHost } from './templates';
import './pages.css';

const TEMPLATES: Record<PageTemplate, (p: { page: Page; host: PageHost }) => React.ReactNode> = {
  brief: BriefPage,
  loops: LoopsPage,
  spend: SpendPage,
  list: ListPage,
  report: ReportPage,
  fleet: FleetPage,
};

export function PageView({ id, host }: { id: string; host: PageHost }) {
  const { core, t } = host;
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState<unknown>('');
  const team = useTeamNow();
  useEffect(() => {
    let live = true;
    const read = () => void getPage(core, id).then((p) => live && (setPage(p), setError('')), (e) => live && setError(e));
    read();
    const timer = setInterval(read, 15_000);
    return () => ((live = false), clearInterval(timer));
  }, [core, id]);
  if (!page) return <div className="pagev" data-page-view={id}>{error ? <ErrorLine t={t} error={error} /> : <p className="dim">{t('pages.loading')}</p>}</div>;
  const bot = team.teammates.find((m) => m.id === page.meta.bot)?.name ?? page.meta.bot;
  const Body = TEMPLATES[page.meta.template];
  const c = page.meta.changes;
  // Only the page's own place's cards, as Decisions scopes them: a Home page any card, a project's page the cards of its
  // project's path. A bare folder name an older core kept matches no card.
  const owner = page.meta.place === 'home' ? host.owner : host.owner.filter((d) => placeOfCard(d) === page.meta.place);
  return (
    <div className="pagev" data-page-view={id} data-page-template={page.meta.template}>
      <div className="pagev-in">
        <header className="page-head">
          <h2>{page.meta.title}</h2>
          <span className="dim">{bot}</span>
          <span className="page-chips">
            {c.new > 0 && <i className="page-chip" data-chip="new">{t('pages.change.new', { n: c.new })}</i>}
            {c.changed > 0 && <i className="page-chip" data-chip="changed">{t('pages.change.changed', { n: c.changed })}</i>}
            {c.gone > 0 && <i className="page-chip" data-chip="gone">{t('pages.change.gone', { n: c.gone })}</i>}
          </span>
        </header>
        <ErrorLine t={t} error={error} className="dim" />
        <Body page={page} host={{ ...host, owner }} />
      </div>
      <PromptBar core={core} t={t} page={page.meta.id} bot={bot} />
    </div>
  );
}
