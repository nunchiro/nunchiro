import type { Key, T } from '../i18n';
import './TccWarningRow.css';

export interface MainAppTccWarningProps {
  readonly warning: boolean;
  readonly held: readonly string[];
  readonly t: T;
  readonly onOpenSettings?: () => void;
}

const GRANT_KEYS: Record<string, Key> = {
  accessibility: 'hands.tcc.grant.accessibility',
  automation_notes: 'hands.tcc.grant.automationNotes',
  automation_system_events: 'hands.tcc.grant.automationSystemEvents',
  calendar: 'hands.tcc.grant.calendar',
  reminders: 'hands.tcc.grant.reminders',
};

export function formatHeldGrants(held: readonly string[], t: T): string {
  return held.map((key) => (Object.hasOwn(GRANT_KEYS, key) ? t(GRANT_KEYS[key]!) : key)).join(', ');
}

/**
 * Red warning row shown in Settings > Permissions if Nunchiro.app or nunchiro-core
 * itself holds macOS TCC grants that belong strictly to Nunchiro Hands.app.
 */
export function TccWarningRow({ warning, held, t, onOpenSettings }: MainAppTccWarningProps) {
  if (!warning || held.length === 0) {
    return null;
  }
  const grants = formatHeldGrants(held, t);
  return (
    <div className="hands-tcc-warn" role="alert" data-testid="hands-tcc-warning-row">
      <div className="hands-tcc-warn-body">
        <div className="hands-tcc-warn-title">
          {t('hands.tcc.title', { grants })}
        </div>
        <p className="hands-tcc-warn-desc">
          {t('hands.tcc.desc')}
        </p>
      </div>
      {onOpenSettings && (
        <button
          type="button"
          className="hands-tcc-warn-btn"
          onClick={onOpenSettings}
        >
          {t('hands.tcc.open')}
        </button>
      )}
    </div>
  );
}
