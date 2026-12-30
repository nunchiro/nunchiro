// Live PR status off: the PR dialog's tabs (PRs, this PR, Issues) say so with Turn on instead of an error line.
import { useEffect, useRef, useState } from 'react';
import { busyRetry, type CoreClient } from '../api';
import type { T } from '../i18n';

/** The core's refusal prefix while live PR status is off. */
export const OFF = 'off:';

export function Off({ core, onOn, t }: { core: Pick<CoreClient, 'prLive'>; onOn: () => void; t: T }) {
  const [busy, setBusy] = useState(false);
  const open = useRef(true);
  useEffect(() => ((open.current = true), () => void (open.current = false)), []);
  const turnOn = () => {
    if (busy) return;
    setBusy(true);
    // A busy core is asked again only while this is on screen.
    void busyRetry(async () => open.current && core.prLive({ op: 'pr_live_set', on: true, offered: true }))
      .then(() => open.current && onOn(), () => {})
      .finally(() => setBusy(false));
  };
  return (
    <p className="pr-off">
      {t('pr.off')}{' '}
      <button className="btn p" aria-disabled={busy || undefined} aria-busy={busy || undefined} onClick={turnOn}>
        {t('pr.turnOn')}
      </button>
    </p>
  );
}
