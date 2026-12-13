import './TccWarningRow.css';

export interface MainAppTccWarningProps {
  readonly warning: boolean;
  readonly held: readonly string[];
  readonly onOpenSettings?: () => void;
}

const GRANT_LABELS: Record<string, string> = {
  accessibility: 'Accessibility',
  automation_notes: 'Automation (Notes)',
  automation_system_events: 'Automation (System Events)',
  calendar: 'Calendar',
  reminders: 'Reminders',
};

export function formatHeldGrants(held: readonly string[]): string {
  return held.map((key) => GRANT_LABELS[key] ?? key).join(', ');
}

/**
 * Red warning row shown in Settings > Permissions if Nunchiro.app or nunchiro-core
 * itself holds macOS TCC grants that belong strictly to Nunchiro Hands.app.
 */
export function TccWarningRow({ warning, held, onOpenSettings }: MainAppTccWarningProps) {
  if (!warning || held.length === 0) {
    return null;
  }
  const labels = formatHeldGrants(held);
  return (
    <div className="hands-tcc-warn" role="alert" data-testid="hands-tcc-warning-row">
      <div className="hands-tcc-warn-body">
        <div className="hands-tcc-warn-title">
          Main app holds macOS permissions ({labels})
        </div>
        <p className="hands-tcc-warn-desc">
          Agent shells started by Nunchiro can inherit permissions granted to Nunchiro.app.
          Remove these grants from Nunchiro.app in System Settings so only Nunchiro Hands.app
          holds them.
        </p>
      </div>
      {onOpenSettings && (
        <button
          type="button"
          className="hands-tcc-warn-btn"
          onClick={onOpenSettings}
        >
          Open Privacy Settings
        </button>
      )}
    </div>
  );
}
