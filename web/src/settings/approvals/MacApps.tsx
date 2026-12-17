// The Mac apps agents may ask to use (crates/nunchiro-core/src/hands/allowlist.rs): who signed each one, and Remove. A
// chat's first request adds an app; nothing is added here. The sign-ins saved for such apps follow.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import { plain } from '../../chat/pending';
import { ErrorLine, rawError } from '../../errors';
import { sendHands } from '../../hands/send';
import { Icon } from '../../icons/Icon';
import type { T } from '../../i18n';
import { Row, Sec } from '../shell/Row';
import { SavedSignIns } from './SavedSignIns';

type MacApp = { bundle_id: string; app_name?: string; maker?: string; revoked?: boolean };

export function MacApps({ core, t }: { core: CoreClient; t: T }) {
  const [apps, setApps] = useState<MacApp[] | null>(null);
  const [error, setError] = useState('');
  const live = useRef(true);
  const load = useCallback(
    () =>
      sendHands(core, 'hands_app_allowlist').then(
        (r) => live.current && (setApps((r as unknown as { entries: MacApp[] }).entries.filter((a) => !a.revoked)), setError('')),
        (e) => live.current && setError(rawError(e)),
      ),
    [core],
  );
  useEffect(() => {
    live.current = true;
    void load();
    return () => void (live.current = false);
  }, [load]);
  const remove = (bundle_id: string) => void sendHands(core, 'hands_app_revoke', { bundle_id }).then(load, (e) => live.current && setError(rawError(e)));
  return (
    <Sec id="h-mac-apps" title={t('hands.apps.title')} help={t('hands.apps.lede')}>
      <ErrorLine t={t} error={error} retry={apps ? undefined : () => void load()} className="err" />
      {apps?.length === 0 && <Row setting="macAppsNone" label={t('hands.apps.none')} />}
      {apps?.map((a) => {
        const name = plain(a.app_name || a.bundle_id);
        return (
          <Row
            key={a.bundle_id}
            setting={`macApp.${a.bundle_id}`}
            label={name}
            desc={
              <>
                {a.maker && `${plain(a.maker)} · `}
                <span className="mono">{plain(a.bundle_id)}</span>
              </>
            }
            control={
              <button type="button" className="btn" aria-label={t('hands.apps.remove', { app: name })} title={t('hands.apps.remove', { app: name })} onClick={() => remove(a.bundle_id)}>
                <Icon name="x" size={14} />
              </button>
            }
          />
        );
      })}
      <SavedSignIns core={core} t={t} />
    </Sec>
  );
}
