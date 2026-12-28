// Settings > Bots: the Bots view (bots/BotsView.tsx) as a page, a second way to the same component and not a second editor.
import { Suspense } from 'react';
import { askNewBot } from '../bots/bots';
import { BotsView } from '../chrome/lazyOverlays';
import { TABLES } from '../i18n';
import { openSession } from '../tree';
import { registerSettingsPage } from './registry';

const word = (key: 'bots.title') => TABLES[document.documentElement.lang as keyof typeof TABLES]?.[key] ?? TABLES.en[key] ?? 'Bots';
registerSettingsPage({
  id: 'bots',
  get title() {
    return word('bots.title');
  },
  group: 'agents',
  fields: ['nightTidy', 'tidyRuns', 'memorySearch', 'keepCopies'].map((key) => ({ key, at: `[data-setting="${key}"]` })), // the rows of Memory for every bot
  render: ({ core, t, sessions = [], projects, closeSettings }) => (
    <Suspense fallback={null}>
      <BotsView leave={closeSettings} core={core} t={t} sessions={sessions} projects={projects} open={(id) => (closeSettings(), openSession(id))} onNew={askNewBot} />
    </Suspense>
  ),
});
