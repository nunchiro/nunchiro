// Live PR status off: the PR dialog's tabs (PRs, this PR, Issues) say so with Turn on instead of an error line.
import type { CoreClient } from '../api';
import type { T } from '../i18n';

/** The core's refusal prefix while live PR status is off. */
export const OFF = 'off:';

export function Off({ core, onOn, t }: { core: Pick<CoreClient, 'prLive'>; onOn: () => void; t: T }) {
  return (
    <p className="pr-off">
      {t('pr.off')}{' '}
      <button className="btn p" onClick={() => void core.prLive({ op: 'pr_live_set', on: true, offered: true }).then(onOn, () => {})}>
        {t('pr.turnOn')}
      </button>
    </p>
  );
}
