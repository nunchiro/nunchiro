import type { T } from '../../i18n';
import { Icon } from '../../icons/Icon';
import './Info.css';

/** What a field means, behind a small "i": the app's tooltip on hover and on keyboard focus, and the button's own
 *  description for a screen reader. Never inside a <label> (a button there takes the label from its control). */
export function Info({ t, label, text }: { t: T; label: string; text: string }) {
  return (
    <button type="button" className="team-info" aria-label={t('team.about', { label })} aria-description={text} data-tip={text}>
      <Icon name="info" size={12} />
    </button>
  );
}
