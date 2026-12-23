import { ErrorLine } from '../../errors';
import type { T } from '../../i18n';
import { Row, Sec } from '../shell/Row';
import { useCoreFeature } from '../useFeatureSetting';
import './reach-warning.css';

/** Reach control at the top of Permissions & Approvals: red warning while off, toggleable row while on. */
export function ReachOffRow({ t }: { t: T }) {
  const [reach, setReach, error, retry, read] = useCoreFeature<string>('life.reach', 'off');
  if (!read) return <ErrorLine t={t} error={error} retry={retry} className="err" />;
  if (reach === 'on') {
    return (
      <Sec label={t('approvals.reachOn.label')}>
        <Row
          setting="reachOn"
          label={t('approvals.reachOn.label')}
          chip={<span className="chip tag">{t('approvals.reachOn.badge')}</span>}
          desc={t('approvals.reachOn.desc')}
          extra={<ErrorLine t={t} error={error} className="err" />}
          control={
            <button type="button" className="btn" data-setting="reachOnTurnOff" onClick={() => void setReach('off')}>
              {t('approvals.reachOn.turnOff')}
            </button>
          }
        />
      </Sec>
    );
  }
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
