// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3 frame 3): Settings > General > What comes
// to you. Cards stay for what cannot be undone, goes outside or changes what the user allowed (locked rows); the rest
// are digest groups the user may switch back to Card. The core takes the switch from the user only (an agent is
// refused), and the same page answers when the Digest opens by itself.
import { useState } from 'react';
import type { CoreClient } from '../api';
import type { Key, T } from '../i18n';
import { Reset, Row, Sec, Seg } from '../settings/shell/Row';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { GROUPS, setMode, setShows, useDaily, type Group, type Shows } from './digest';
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

export function DigestSettings({ core, t }: { core: CoreClient; t: T }) {
  const { d } = useDaily(core);
  const [failed, setFailed] = useState(false);
  const run = (p: Promise<void>) => (setFailed(false), void p.catch(() => setFailed(true)));
  const lock = (k: Key) => (
    <span className="dg-lock">
      <StrokeIcon name="lock" size={12} />
      {t(k)}
    </span>
  );
  const grp = (k: Key) => (
    <div className="place-grp" role="heading" aria-level={3}>
      {t(k)}
    </div>
  );
  return (
    <Sec id="h-digest" title={t('digest.set.title')} lede={t('digest.set.lede')} className="place-sec dg-set">
      {grp('digest.set.cardsHead')}
      {LOCKED.map(([l, n]) => (
        <Row key={l} label={t(l)} desc={t(n)} control={lock(l === 'digest.set.outbox' ? 'digest.set.outboxOn' : 'digest.set.always')} />
      ))}
      {grp('digest.set.rulesHead')}
      {BY_RULES.map(([l, n]) => (
        <Row key={l} label={t(l)} desc={t(n)} control={lock('digest.set.byRules')} />
      ))}
      {grp('digest.set.digestHead')}
      {GROUPS.map((g: Group) => (
        <Row
          key={g}
          label={t(`digest.set.g.${g}`)}
          desc={t(`digest.set.g.${g}Note`)}
          reset={<Reset t={t} label={t(`digest.set.g.${g}`)} show={d?.modes[g] === 'card'} run={() => run(setMode(core, g, 'digest'))} />}
          control={<Seg name={`dg-${g}`} value={d ? (d.modes[g] ?? 'digest') : null} label={t(`digest.set.g.${g}`)} onChange={(v) => run(setMode(core, g, v))} options={[['card', t('digest.set.card')], ['digest', t('digest.set.digest')]]} />}
        />
      ))}
      <Row
        label={t('digest.set.shows')}
        desc={t('digest.set.showsNote')}
        reset={<Reset t={t} label={t('digest.set.shows')} show={!!d && d.shows !== 'first'} run={() => run(setShows(core, 'first'))} />}
        why={failed && <p className="place-err" role="status">{t('digest.set.failed')}</p>}
        control={<Seg name="dg-shows" value={d?.shows ?? null} label={t('digest.set.shows')} onChange={(v) => run(setShows(core, v))} options={SHOWS.map((s) => [s, t(`digest.set.${s}`)])} />}
      />
      <div className="place-always" role="note">
        <StrokeIcon name="lock" size={14} />
        <span>
          <b>{t('digest.set.fixed')}</b> {t('digest.set.fixedText')}
        </span>
        <span className="place-always-off">{t('lead.rules.alwaysOff')}</span>
      </div>
    </Sec>
  );
}
