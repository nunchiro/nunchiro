// Settings > Team and Permissions & Approvals point to the Bots view: Bots is its own view, in their place.
import type { T } from '../i18n';
import { openBots } from './bots';

/** The way to the Bots view, as a button in a Settings page's top bar. */
export const OpenBots = ({ t }: { t: T }) => (
  <button type="button" className="btn" data-open-bots onClick={() => openBots()}>
    {t('bots.open')}
  </button>
);
