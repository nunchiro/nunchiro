import { ErrorLine } from '../../errors';
import type { T } from '../../i18n';
import { Row, Sec } from '../shell/Row';
import { useCoreFeature } from '../useFeatureSetting';
import './reach-warning.css';

/** Red warning row shown at the top of Permissions & Approvals whenever `life.reach` is off. */
export function ReachOffRow({ t }: { t: T }) {
  const [reach, setReach, error, , read] = useCoreFeature<string>('life.reach', 'off');
  if (!read || reach === 'on') return null;
  return (
    <Sec label={t('approvals.reachOff.label')} className="sdanger reach-off-sec">
      <Row
        setting="reachOff"
        className="reach-off-row"
        label={t('approvals.reachOff.label')}
        chip={<span className="chip err">{t('approvals.reachOff.badge')}</span>}
        desc={
          <span role="alert">
            {t('approvals.reachOff.desc')}
          </span>
        }
        extra={<ErrorLine t={t} error={error} className="err" />}
        control={
          <button type="button" className="btn danger" data-setting="reachOffTurnOn" onClick={() => void setReach('on')}>
            {t('approvals.reachOff.turnOn')}
          </button>
        }
      />
    </Sec>
  );
}
