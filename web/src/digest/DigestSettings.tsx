// D3 (L11-3): Settings > Team > Reporting (Card vs Digest), moved from General.
// Cards stay for what cannot be undone, goes outside or changes what the user allowed (locked rows); the rest
// are digest groups the user may switch back to Card. The core takes the switch from the user only (an agent is
// refused), and the same card answers when the Digest opens by itself.
import { useState } from 'react';
import type { CoreClient } from '../api';
import type { Key, T } from '../i18n';
import { Icon } from '../icons/Icon';
import { Reset, Row, Sec, Seg } from '../settings/shell/Row';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { fetchDaily, GROUPS, setMode, setShows, useDaily, type Group, type Shows } from './digest';
import '../lead/lead.css';
import './digest.css';

const LOCKED: [Key, Key][] = [
  ['digest.set.outbox', 'digest.set.outboxNote'],
  ['digest.set.permissions', 'digest.set.permissionsNote'],
  ['digest.set.deletes', 'digest.set.deletesNote'],
  ['digest.set.ruleChange', 'digest.set.ruleChangeNote'],
  ['digest.set.spend', 'digest.set.spendNote'],
  ['digest.set.goalEnd', 'digest.set.goalEndNote'],
  ['digest.set.question', 'digest.set.questionNote'],
];
const BY_RULES: [Key, Key][] = [
  ['digest.set.main', 'digest.set.mainNote'],
  ['digest.set.direction', 'digest.set.directionNote'],
];
const SHOWS: Shows[] = ['first', 'morning', 'off'];

export function DigestSettings({
  core,
  t,
  leadOff = false,
  scopeTag,
}: {
  core: CoreClient;
  t: T;
  leadOff?: boolean;
  scopeTag?: string;
}) {
  const { d, err, set } = useDaily(core);
  const [failed, setFailed] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const [retryErr, setRetryErr] = useState(false);
  const readFailed = !d && (!!err || retryErr);
  const run = (p: Promise<void>) => (setFailed(false), void p.catch(() => setFailed(true)));
  const retry = () => {
    setRetrying(true);
    setRetryErr(false);
    void fetchDaily(core)
      .then((got) => set(got))
      .catch(() => setRetryErr(true))
      .finally(() => setRetrying(false));
  };
  const lock = (k: Key) => (
    <span className="dg-lock">
      <StrokeIcon name="lock" size={12} />
      {t(k)}
    </span>
  );
  const body = (
    <>
      {readFailed && (
        <div className="dg-err" role="alert">
          <span>{t('digest.set.readFailed')}</span>
          <button type="button" className="btn sm" disabled={retrying} aria-busy={retrying || undefined} onClick={retry}>
            {t('digest.set.retry')}
          </button>
        </div>
      )}
      {GROUPS.map((g: Group) => (
        <Row
          key={g}
          setting={`digest.${g}`}
          label={t(`digest.set.g.${g}`)}
          desc={t(`digest.set.g.${g}Note`)}
          reset={
            !readFailed ? (
              <Reset t={t} label={t(`digest.set.g.${g}`)} show={d?.modes[g] === 'card'} run={() => run(setMode(core, g, 'digest'))} />
            ) : undefined
          }
          control={
            <Seg
              name={`dg-${g}`}
              setting={`digest.${g}`}
              value={d ? (d.modes[g] ?? 'digest') : null}
              label={t(`digest.set.g.${g}`)}
              disabled={readFailed}
              onChange={(v) => run(setMode(core, g, v))}
              options={[
                ['card', t('digest.set.card')],
                ['digest', t('digest.set.digest')],
              ]}
            />
          }
        />
      ))}
      <Row
        setting="digest.shows"
        label={t('digest.set.shows')}
        desc={t('digest.set.showsNote')}
        reset={
          !readFailed ? (
            <Reset t={t} label={t('digest.set.shows')} show={!!d && d.shows !== 'first'} run={() => run(setShows(core, 'first'))} />
          ) : undefined
        }
        why={failed && <p className="place-err" role="status">{t('digest.set.failed')}</p>}
        control={
          <Seg
            name="dg-shows"
            setting="digest.shows"
            value={d?.shows ?? null}
            label={t('digest.set.shows')}
            disabled={readFailed}
            onChange={(v) => run(setShows(core, v))}
            options={SHOWS.map((s) => [s, t(`digest.set.${s}`)])}
          />
        }
      />
      <details className="dg-fold" data-digest-disclosure="always">
        <summary>
          <Icon name="chevron-right" size={12} />
          {t('digest.set.alwaysDisclosure', { n: LOCKED.length })}
        </summary>
        {LOCKED.map(([l, n]) => (
          <Row key={l} label={t(l)} desc={t(n)} control={lock(l === 'digest.set.outbox' ? 'digest.set.outboxOn' : 'digest.set.always')} />
        ))}
      </details>
      <details className="dg-fold" data-digest-disclosure="by-rules">
        <summary>
          <Icon name="chevron-right" size={12} />
          {t('digest.set.byRulesDisclosure', { n: BY_RULES.length })}
        </summary>
        {BY_RULES.map(([l, n]) => (
          <Row key={l} label={t(l)} desc={t(n)} control={lock('digest.set.byRules')} />
        ))}
      </details>
    </>
  );
  return (
    <Sec
      id="h-digest"
      title={t('digest.set.reportingTitle')}
      help={t('digest.set.coreNote')}
      scopeTag={scopeTag}
      className="dg-set"
    >
      {leadOff ? (
        <div className="dg-off">
          <p>{t('digest.set.leadOff')}</p>
          <details className="dg-fold" data-digest-disclosure="lead-off">
            <summary>
              <Icon name="chevron-right" size={12} />
              {t('digest.set.show')}
            </summary>
            {body}
          </details>
        </div>
      ) : (
        body
      )}
    </Sec>
  );
}
