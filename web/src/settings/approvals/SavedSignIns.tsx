// The sign-ins saved in Nunchiro Hands for Mac apps: their names, and how to delete them. Nothing is read before the
// owner asks, because the list opens with Touch ID.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import { plain } from '../../chat/pending';
import { ErrorLine, rawError } from '../../errors';
import { fetchVault, itemName } from '../../hands/secret';
import { sendHands } from '../../hands/send';
import { Icon } from '../../icons/Icon';
import type { T } from '../../i18n';
import type { HandsOp, VaultItem } from '../../wire/hands.gen';
import { Row } from '../shell/Row';
import { once } from '../../once';

/** Nunchiro Hands did not say that the delete is done, or only a part of it is. */
const UNSURE = /\b(?:may_have_run|item_not_removed): /;

export function SavedSignIns({ core, t }: { core: CoreClient; t: T }) {
  const [items, setItems] = useState<VaultItem[] | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [sure, setSure] = useState(false);
  const live = useRef(true);
  useEffect(() => ((live.current = true), () => void (live.current = false)), []);
  /** The list after `work`, or what went wrong. */
  const run = (work: Promise<VaultItem[]>) => {
    setBusy(true);
    setError('');
    setSure(false);
    work.then((i) => live.current && setItems(i), (e) => live.current && setError(rawError(e))).finally(() => live.current && setBusy(false));
  };
  const drop = (op: HandsOp, id?: string) =>
    run(
      sendHands(core, op, id ? { id } : {}).then(
        () => (items ?? []).filter((i) => !!id && i.id !== id),
        async (e) => {
          // Some or all of it can be gone: the list is read again before anything can be pressed.
          if (UNSURE.test(rawError(e))) {
            const now = await fetchVault(core).catch(() => null);
            if (live.current) setItems(now);
          }
          throw e;
        },
      ),
    );
  return (
    <>
      <Row
        setting="savedSignIns"
        label={t('hands.vault.title')}
        desc={t(sure ? 'hands.vault.sure' : items?.length === 0 ? 'hands.vault.none' : 'hands.vault.desc')}
        control={
          <>
            {sure ? (
              <button type="button" className="btn" onClick={() => setSure(false)}>
                {t('hands.vault.keep')}
              </button>
            ) : (
              <button type="button" className="btn" disabled={busy} onClick={() => run(fetchVault(core))}>
                {t('hands.vault.show')}
              </button>
            )}
            <button type="button" className={sure ? 'btn danger' : 'btn'} disabled={busy} onClick={once(() => (sure ? drop('hands_vault_wipe') : setSure(true)))}>
              {t(sure ? 'hands.vault.wipeYes' : 'hands.vault.wipe')}
            </button>
          </>
        }
      />
      <ErrorLine t={t} error={error} className="err" />
      {items?.map((i) => {
        const name = itemName(i);
        return (
          <Row
            key={i.id}
            setting={`savedSignIn.${i.id}`}
            label={name}
            desc={
              <>
                {`${t(i.has_password && i.has_totp ? 'hands.vault.both' : i.has_totp ? 'hands.vault.code' : 'hands.vault.password')} · `}
                <span className="mono">{plain(i.origin || i.app_bundle_id)}</span>
              </>
            }
            control={
              <button type="button" className="btn" disabled={busy} aria-label={t('hands.vault.remove', { name })} title={t('hands.vault.remove', { name })} onClick={() => drop('hands_vault_remove', i.id)}>
                <Icon name="x" size={14} />
              </button>
            }
          />
        );
      })}
    </>
  );
}
