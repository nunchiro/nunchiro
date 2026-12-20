// A bot's Mac apps in one line on its own page: the same chips and the same sealed settings as Settings > Permissions &
// Approvals > Mac apps, which Edit opens.
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine } from '../errors';
import { useMacApps, wantBot } from '../hands/macapps/macApps';
import { AppIcon, StartChip } from '../hands/macapps/parts';
import type { T } from '../i18n';
import { openSetting } from '../settings/agents/open';
import { push as pushUndo } from '../undo/store';
import type { Bot } from './bots';

/** More than these leave the line: Edit shows them all. */
const SHOWN = 3;

export function BotMacApps({ core, t, bot }: { core: CoreClient; t: T; bot: Bot }) {
  const { page, error, change } = useMacApps(core);
  const name = plain(bot.name);
  const mine = page?.apps.flatMap((app) => app.bots.filter((b) => b.bot === bot.id).map((b) => ({ app, auto: b.auto }))) ?? [];
  const may = page?.bots.some((b) => b.id === bot.id && b.hands);
  const none = page && (page.standing === 'confirm' ? 'hands.apps.confirm' : may ? 'hands.apps.noApps' : 'hands.apps.botOff');
  return (
    <section className="bot-card" data-bot-mac-apps aria-label={t('hands.apps.title')}>
      <div className="bot-mac">
        <b>{t('hands.apps.title')}</b>
        <div className="ma-chips">
          {mine.slice(0, SHOWN).map(({ app, auto }) => {
            const set = (start: 'auto' | 'ask' | 'remove') => change({ kind: 'bot', bundle_id: app.bundle_id, bot: bot.id, start });
            const remove = () => void set('remove').then((ok) => ok && pushUndo({ label: t('hands.apps.botRemoved', { bot: name, app: plain(app.name) }), undo: () => set(auto ? 'auto' : 'ask') }));
            return <StartChip key={app.bundle_id} t={t} app={app} bot={bot.id} who={name} auto={auto} name={plain(app.name)} icon={<AppIcon core={core} bundle={app.bundle_id} size={18} />} change={(c) => void change(c)} onRemove={remove} />;
          })}
          {mine.length > SHOWN && <span className="ma-none">+{mine.length - SHOWN}</span>}
          {!mine.length && none && <span className="ma-none">{t(none)}</span>}
        </div>
        <button type="button" className="btn q sm" data-mac-apps-edit aria-label={t('hands.apps.editAll')} onClick={() => (wantBot(bot.id), openSetting('approvals', 'macApps'))}>
          {t('hands.apps.edit')}
        </button>
      </div>
      <ErrorLine t={t} error={error} />
    </section>
  );
}
