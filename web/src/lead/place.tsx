// How a project's Lead works: the rules on the project's page in Settings. The core refuses every change from an agent
// (ledger/ops.rs), so only this window, the user, sets them.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { openSetting } from '../settings/agents/open';
import { AddOne, PathChip } from '../settings/shell/AddOne';
import { Reset, Row, Sec, Seg, Select, Switch } from '../settings/shell/Row';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { SCOPE_PROJECT } from '../settings/shell/scope';
import { writeFeature } from '../settings/useFeatureSetting';
import type { Session } from '../types';
import { GeminiOwnAutoRow } from './GeminiOwnAutoRow';
import { choiceOf, mergeNotes, saveChoice, type MergeChoice } from './mergeAsk';
import { setPlace, useTasks, type Place, type PlaceOp } from './tasks';
import { openInEditor } from '../files/open';
import { PLAIN } from '../plainText';
import { imeKey } from '../keys';

const WAYS = ['auto', 'team', 'solo'] as const;
const SEATS = ['ask', 'edits', 'auto'] as const;
/** The rules' field key: the palette's settings.projects.place and the deep link's target. */
export const PLACE_FIELD = 'place';

/** Opens the rules on the page of `project` in Settings. */
export function openPlace(project: string) {
  writeFeature(SCOPE_PROJECT, project);
  openSetting('projects', PLACE_FIELD);
}

/** The day-one card's one sentence for the place's way (mockup panel 3). */
export const daySentence = (t: T, way: Place['way']) => t(`lead.day.${way === 'strict' ? 'team' : way}`);

/** The Team view head's gear: opens this project's rules. */
export function PlaceGear({ t, project }: { t: T; project: string }) {
  const label = t('lead.place.title');
  return (
    <button type="button" className="teamv-gear" aria-label={label} data-tip={label} data-place-gear onClick={() => openPlace(project)}>
      <Icon name="gear" size={14} />
    </button>
  );
}

/** What a project's page sets in its Place, each with whether it differs from a new place's value: the one list, for the
 *  page's Resets and for a worktree's own line (features/projects.tsx). A new `PlaceOp` without an entry is a type error. */
export const CHANGED: Record<Exclude<PlaceOp, `direction-${string}`> | 'runs-on' | 'needs', (p: Partial<Place>) => boolean> = {
  way: (p) => p.way !== 'auto',
  grant: (p) => p.seats !== 'auto',
  auto: (p) => p.auto === false,
  account: (p) => !!p.account,
  'merge-rule': (p) => choiceOf(p) !== 'default',
  'default-branch': (p) => !!p.default_branch,
  coordinator: (p) => !!p.coordinator,
  judge: (p) => p.judge !== undefined,
  'review-paths': (p) => !!p.review_paths?.length,
  unattended: (p) => p.unattended === 'act',
  'small-fixes': (p) => p.small_fixes === false,
  'reviewer-family': (p) => p.reviewer_family === false,
  heavy: (p) => !!p.one_heavy,
  'runs-on': (p) => !!(p.runs_on || p.default_machine),
  needs: (p) => !!p.needs?.length,
};

type RulesProps = { core: CoreClient; t: T; project: string; sessions: Session[] };

function useRules({ core, t, project, sessions }: RulesProps) {
  const { place } = useTasks(core, project, true, sessions);
  const [err, setErr] = useState<false | PlaceOp | 'playbook-file'>(false); // the row whose change failed, or the file
  const set = (operation: PlaceOp, text: string) => (setErr(false), setPlace(core, project, operation, text).then(() => true, () => (setErr(operation), false)));
  const reset = (label: string, operation: keyof typeof CHANGED & PlaceOp, text: string) => <Reset t={t} label={label} show={!!place && CHANGED[operation](place)} run={() => set(operation, text)} />;
  const failed = (op: PlaceOp | 'playbook-file') => err === op && <p className="place-err" role="status">{t('lead.way.failed')}</p>;
  return { place, set, reset, failed, setErr };
}

export function MergeRules({ core, t, project, sessions }: RulesProps) {
  const { place } = useTasks(core, project, true, sessions);
  const [failed, setFailed] = useState(false);
  const choice = place && choiceOf(place);
  const label = t('lead.merge.ask');
  const choose = async (want: MergeChoice | 'custom') => {
    if (!place || want === 'custom') return;
    setFailed(false);
    await saveChoice(core, project, want, (choice) => setPlace(core, project, 'merge-rule', choice)).catch(() => setFailed(true));
  };
  return (
    <Row
      setting="projects.mergeAsk"
      label={label}
      desc={place && mergeNotes(place).map((k) => t(k)).join(' ')}
      why={failed && <p className="place-err" role="status">{t('lead.way.failed')}</p>}
      reset={<Reset t={t} label={label} show={!!place && CHANGED['merge-rule'](place)} run={() => void choose('default')} />}
      control={
        <Seg
          name="place-merge-ask"
          value={choice}
          label={label}
          disabled={!place}
          onChange={(v) => void choose(v)}
          options={[['default', t('lead.merge.default')], ['every', t('lead.merge.every')], ['never', t('lead.merge.never')], ...(choice === 'custom' ? [['custom', t('lead.merge.custom')] as ['custom', string]] : [])]}
        />
      }
    />
  );
}

export function PlaceRules(props: RulesProps) {
  const { core, t, project } = props;
  const { place, set, reset, failed, setErr } = useRules(props);
  const way = place?.way === 'strict' ? 'team' : place?.way;
  const [typing, setTyping] = useState(false); // the user's own test command: a one-line field in place of the list
  const [labels, setLabels] = useState<string[]>([]); // registered accounts; none: no row
  useEffect(() => {
    let live = true;
    void core.accounts(true).then((r) => live && setLabels([...new Set(r.accounts.filter((a) => !a.default).map((a) => a.label))]), () => {});
    return () => {
      live = false;
    };
  }, [core]);
  const judge = place?.judge === undefined ? 'default' : place.judge === '' ? 'none' : 'custom';
  const paths = place?.review_paths ?? [];
  const openFile = () => void core.request({ op: 'task', operation: 'playbook-file', project, text: '' }).then((r) => openInEditor(core, (r as { text: string }).text)).catch(() => setErr('playbook-file'));
  return (
    <>
      <Sec id="h-pj-checks" className="place-sec" title={t('lead.rules.checks')}>
        <Row
          why={failed('way')}
          label={t('lead.way.group')}
          desc={way && t(`lead.way.${way}Note`)}
          reset={reset(t('lead.way.group'), 'way', 'auto')}
          control={<Seg name="place-way" setting={PLACE_FIELD} value={way ?? null} label={t('lead.way.group')} onChange={(v) => set('way', v)} options={WAYS.map((w) => [w, t(`lead.way.${w}`)])} />}
        />
        <Row why={failed('reviewer-family')} label={t('lead.rules.family')} desc={t('lead.rules.familyNote')} reset={reset(t('lead.rules.family'), 'reviewer-family', 'on')} control={<Switch checked={place?.reviewer_family !== false} label={t('lead.rules.family')} disabled={!place} onChange={(on) => set('reviewer-family', on ? 'on' : 'off')} />} />
        <Row
          setting="projects.testCommand"
          why={failed('judge')}
          label={t('lead.rules.judge')}
          desc={t('lead.rules.judgeNote')}
          reset={reset(t('lead.rules.judge'), 'judge', 'default')}
          control={
            typing ? (
              <JudgeField t={t} start={place?.judge || place?.judge_found || ''} done={(text) => (setTyping(false), text !== null && set('judge', text.trim() ? text.trim() : ''))} />
            ) : (
              <Select value={judge} label={t('lead.rules.judge')} disabled={!place} onChange={(v) => (v === 'type' ? setTyping(true) : set('judge', v === 'none' ? '' : 'default'))}>
                <option value="default">{!place ? t('mw.diff.loading') : place.judge_found ? t('lead.rules.judgeAuto', { command: place.judge_found }) : t('lead.rules.judgeNotFound')}</option>
                <option value="none">{t('lead.rules.none')}</option>
                {judge === 'custom' && <option value="custom">{place?.judge}</option>}
                {/* data-action: no value, so the reset walk leaves it. */}
                <option value="type" data-action>
                  {t('lead.rules.custom')}
                </option>
              </Select>
            )
          }
        />
        <Row
          why={failed('review-paths')}
          label={t('lead.rules.paths')}
          desc={t('lead.way.pathsNote')}
          reset={reset(t('lead.rules.paths'), 'review-paths', '')}
          control={<Paths t={t} paths={paths} disabled={!place} onChange={(next) => set('review-paths', next.join('\n'))} />}
        />
      </Sec>
      <Sec id="h-pj-while" title={t('lead.rules.while')}>
        <Row
          setting="projects.workerRights"
          why={failed('grant')}
          label={t('lead.seats.group')}
          desc={place && t(place.seats === 'auto' ? 'lead.place.seatsAuto' : place.seats === 'edits' ? 'lead.place.seatsEdits' : 'lead.place.seatsAsk')}
          reset={reset(t('lead.seats.group'), 'grant', 'auto')}
          control={<Seg name="place-seats" value={place?.seats ?? null} label={t('lead.seats.group')} onChange={(v) => set('grant', v)} options={SEATS.map((s) => [s, t(`lead.seats.${s}Short`)])} />}
        />
        <GeminiOwnAutoRow core={core} t={t} project={project} sessions={props.sessions} />
        <Row
          setting="projects.unattendedRun"
          why={failed('unattended')}
          label={t('lead.rules.unattended')}
          desc={t(place?.unattended === 'act' ? 'lead.rules.actNote' : 'lead.rules.cardNote')}
          reset={reset(t('lead.rules.unattended'), 'unattended', 'card')}
          control={<Seg name="place-unattended" value={place ? (place.unattended ?? 'card') : null} label={t('lead.rules.unattended')} onChange={(v) => set('unattended', v)} options={[['card', t('lead.rules.card')], ['act', t('lead.rules.act')]]} />}
        />
        <Row setting="projects.smallFixes" why={failed('small-fixes')} label={t('lead.rules.small')} desc={t('lead.rules.smallNote')} reset={reset(t('lead.rules.small'), 'small-fixes', 'on')} control={<Switch checked={place?.small_fixes !== false} label={t('lead.rules.small')} disabled={!place} onChange={(on) => set('small-fixes', on ? 'on' : 'off')} />} />
        <Row setting="projects.autoAdvance" why={failed('auto')} label={t('lead.auto.group')} desc={t('lead.place.autoNote')} reset={reset(t('lead.auto.group'), 'auto', 'on')} control={<Switch checked={place?.auto !== false} label={t('lead.auto.group')} disabled={!place} onChange={(on) => set('auto', on ? 'on' : 'off')} />} />
        {labels.length > 0 && (
          <Row
            label={t('lead.account.group')}
            desc={t('lead.account.note')}
            why={failed('account')}
            control={
              <Select value={place?.account ?? ''} onChange={(v) => set('account', v || 'own')} label={t('lead.account.group')} disabled={!place}>
                <option value="">{t('lead.account.own')}</option>
                {labels.map((l) => (
                  <option key={l} value={l}>
                    {l}
                  </option>
                ))}
              </Select>
            }
          />
        )}
        <Row
          label={t('lead.rules.heavy')}
          desc={t('lead.rules.heavyNote')}
          reset={reset(t('lead.rules.heavy'), 'heavy', 'auto')}
          control={<Seg name="place-heavy" value={place ? (place.one_heavy ? 'one' : 'auto') : null} label={t('lead.rules.heavy')} onChange={(v) => set('heavy', v)} options={[['auto', t('lead.rules.heavyAuto')], ['one', t('lead.rules.heavyOne')]]} />}
          why={failed('heavy')}
        />
        <Row
          setting="projects.writers"
          label={t('lead.rules.writers')}
          desc={t('lead.rules.writersNote')}
          control={
            // tabIndex: the search result of this row focuses it.
            <span className="place-enforced" tabIndex={-1}>
              <StrokeIcon name="lock" size={12} />
              {t('lead.rules.writersOn')}
            </span>
          }
        />
      </Sec>
      <Sec label={t('lead.rules.openFile')}>
        <div className="place-always" role="note">
          <StrokeIcon name="lock" size={14} />
          <span>
            <b>{t('lead.rules.always')}</b> {t('lead.rules.alwaysText')}
          </span>
          <span className="place-always-off">{t('lead.rules.alwaysOff')}</span>
        </div>
        <p className="place-quiet">{t('lead.rules.outbox')}</p>
        <p className="place-quiet">{t('lead.place.quiet')}</p>
        <Row
          label={t('lead.rules.fileNote')}
          why={failed('playbook-file')}
          control={
            <button type="button" className="btn" onClick={openFile}>
              {t('lead.rules.openFile')}
            </button>
          }
        />
      </Sec>
    </>
  );
}

/** The paths a reviewer always checks: each with its remove, and the field that adds one. */
function Paths({ t, paths, disabled, onChange }: { t: T; paths: string[]; disabled: boolean; onChange: (next: string[]) => Promise<boolean> }) {
  const add = (text: string) => {
    const p = text.replace(/^\.\//, '');
    // The core takes at most 20 paths inside the project (ledger/route.rs `rule`): a path outside it is not added. One that
    // is too long goes to the core, whose refusal keeps the field open with its text.
    if (p && !p.startsWith('/') && !p.split('/').includes('..') && !paths.includes(p) && paths.length < 20) return onChange([...paths, p]);
  };
  return (
    <div className="place-paths">
      {paths.map((p) => (
        <PathChip key={p} path={p} remove={t('lead.rules.pathRemove', { path: p })} onRemove={() => onChange(paths.filter((x) => x !== p))} />
      ))}
      <AddOne label={t('lead.rules.pathNew')} name={t('lead.rules.pathAdd')} field={t('lead.rules.pathField')} placeholder="src/auth/" disabled={disabled} add={add} />
    </div>
  );
}

/** The user's own test command (the core's `judge`): one command line (Enter keeps it, Esc leaves it as it was). The core stores it as the user's judge;
 *  an agent can never set it. Empty is none. */
function JudgeField({ t, start, done }: { t: T; start: string; done: (text: string | null) => void }) {
  const [text, setText] = useState(start);
  return (
    <input {...PLAIN}
      autoFocus
      className="place-judge-in"
      aria-label={t('lead.rules.judge')}
      maxLength={300}
      value={text}
      onChange={(e) => setText(e.target.value.replace(/\n/g, ' '))}
      // Leaving the field as it opened (nothing typed) changes nothing, as Esc: it is no new judge.
      onBlur={() => done(text.trim() === start.trim() ? null : text)}
      onKeyDown={(e) => {
        if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
        if (e.key === 'Enter') done(text.trim() === start.trim() ? null : text);
        else if (e.key === 'Escape') (e.stopPropagation(), done(null));
      }}
    />
  );
}
