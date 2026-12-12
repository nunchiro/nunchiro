// SET-PARITY-01: the two S5 values (mobile-and-approvals spec 3.3), stored in the core so the phone reads the same ones.
// Nothing acts on either yet, and each row says so. This Mac only: the core's remote settings list does not hold them.
import type { T } from '../../i18n';
import { ErrorLine } from '../../errors';
import { Reset, Row, Sec, Seg, Switch } from '../shell/Row';
import { useScope } from '../shell/scope';
import { useCoreFeature } from '../useFeatureSetting';

const DAYS = ['3', '7', '14'] as const;
type Days = (typeof DAYS)[number];

export function MergeQueueRows({ t }: { t: T }) {
  const { isRemote } = useScope();
  const [guard, setGuard, guardError, guardRetry, guardRead] = useCoreFeature<boolean>('git.auto_enqueue_guard', true);
  const [days, setDays, daysError, daysRetry, daysRead] = useCoreFeature<number>('git.stale_worktree_retention', 7);
  if (isRemote) return null;
  const kept = DAYS.find((d) => Number(d) === days) ?? '7';
  return (
    <Sec id="h-merge-queue" title={t('git.s5.section')}>
      <Row
        setting="s5-guard"
        label={t('git.s5.guard')}
        desc={t('git.s5.guardDesc')}
        reset={<Reset t={t} label={t('git.s5.guard')} show={!guard} run={() => void setGuard(null)} />}
        extra={<ErrorLine t={t} error={guardError} retry={guardRetry} className="err" />}
        control={guardRead ? <Switch setting="autoEnqueueGuard" label={t('git.s5.guard')} checked={guard} onChange={(v) => void setGuard(v)} /> : null}
      />
      <Row
        setting="s5-stale"
        label={t('git.s5.stale')}
        desc={t('git.s5.staleDesc')}
        reset={<Reset t={t} label={t('git.s5.stale')} show={kept !== '7'} run={() => void setDays(null)} />}
        extra={<ErrorLine t={t} error={daysError} retry={daysRetry} className="err" />}
        control={daysRead ? <Seg<Days> name="stale-retention" setting="staleRetention" label={t('git.s5.stale')} value={kept} options={DAYS.map((d) => [d, t('git.s5.days', { n: d })])} onChange={(v) => void setDays(Number(v))} /> : null}
      />
    </Sec>
  );
}
