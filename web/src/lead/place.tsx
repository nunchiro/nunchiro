// Ticket 1099 (owner 11-24, mockup docs/design/cohesion-1099 panels 1-3): how a project's lead works (way of working, what
// its seats may do, auto-advance) is a setting, so it lives in Settings > Team as one section per project.
// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F2): the same section is the user's switchboard, grouped
// Merging / Checks / Running / Budget. The core refuses every change from an agent. It enforces the merge rules, the
// judge, the required review paths and "Before an unattended run" (the goal run's Direction card, lead/goal.tsx); the
// turn budget is stored for the coordinator turnover that comes with the next update, and its row says so.
// The Team view's gear and the day-one card's "Change" open that section on their project. The core still refuses these
// place ops from a session (ledger.rs `op @ ("way" | "grant" | "auto" | ...)`): only this page, the user, sets them.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { openSetting } from '../settings/agents/open';
import { Reset, Row, Sec, Seg, Select, StepBox, Switch } from '../settings/shell/Row';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { SCOPE_PROJECT, useScope } from '../settings/shell/scope';
import { writeFeature } from '../settings/useFeatureSetting';
import { basename, type ProjectHome } from '../tree';
import type { Session } from '../types';
import { setPlace, useTasks, type Place, type PlaceOp } from './tasks';
import { openInEditor } from '../files/open';
import { PLAIN } from '../plainText';
import { imeKey } from '../keys';

const WAYS = ['auto', 'team', 'solo'] as const;
const SEATS = ['ask', 'edits', 'auto'] as const;
const TURN_BUDGET_DEFAULT = 150;
const TURN_BUDGET_MIN = 1;
const TURN_BUDGET_MAX = 1000;
const CONTEXT_DEFAULT = 80;
const CONTEXT_MIN = 50;
const CONTEXT_MAX = 95;
/** The section's field key: the palette's settings.team.place and the deep link's target. */
export const PLACE_FIELD = 'place';

/** Opens Settings > Team > How this place works scoped to `project`. */
export function openPlace(project: string) {
  writeFeature(SCOPE_PROJECT, project);
  openSetting('team', PLACE_FIELD);
}

/** The day-one card's one sentence for the place's way (mockup panel 3). */
export const daySentence = (t: T, way: Place['way']) => t(`lead.day.${way === 'strict' ? 'team' : way}`);

/** The Team view head's gear (mockup panel 2): opens this project's section. */
export function PlaceGear({ t, project }: { t: T; project: string }) {
  const label = t('lead.place.title');
  return (
    <button type="button" className="teamv-gear" aria-label={label} data-tip={label} data-place-gear onClick={() => openPlace(project)}>
      <Icon name="gear" size={14} />
    </button>
  );
}

/** Settings > Team's first section (mockup panel 1). Reads active project from the shared Settings Scope bar. */
export function PlaceSection({ core, t, projects, homes, sessions, onSummary }: { core: CoreClient; t: T; projects: string[]; homes: ProjectHome[]; sessions: Session[]; onSummary?: (s: { project: string; place: Place } | null) => void }) {
  const { project: scopeProject, setProject } = useScope();
  const shown = scopeProject && projects.includes(scopeProject) ? scopeProject : '';
  const { place } = useTasks(core, shown || null, true, sessions);
  const way = place?.way === 'strict' ? 'team' : place?.way;
  const [err, setErr] = useState<false | 'account' | 'other'>(false); // the row whose change failed
  const [typing, setTyping] = useState(false); // Judge's Custom…: a one-line field in place of the list
  // Ticket 1120: the registered accounts' labels (never the "Your own" rows); with none, the row is not drawn.
  const [labels, setLabels] = useState<string[]>([]);
  useEffect(() => {
    let live = true;
    void core.accounts(true).then((r) => live && setLabels([...new Set(r.accounts.filter((a) => !a.default).map((a) => a.label))]), () => {});
    return () => {
      live = false;
    };
  }, [core]);
  // The page summary (mockup panel 1: "nunchiro Always") says the shown project's way.
  useEffect(() => onSummary?.(shown && place ? { project: shown, place } : null), [shown, place, onSummary]);
  if (projects.length === 0) {
    return (
      <Sec id="h-place" className="place-sec" title={t('lead.place.title')}>
        <div className="sempty-card">
          <Icon name="file-directory" size={16} />
          <p>{t('lead.place.noProjects')}</p>
          <button type="button" className="btn" data-setting={PLACE_FIELD} onClick={() => openSetting('projects', '')}>
            {t('projectsPage.open')}
          </button>
        </div>
      </Sec>
    );
  }
  if (!shown) {
    const shares = (h: ProjectHome) => h.machine && homes.some((q) => q.machine !== h.machine && basename(q.project) === basename(h.project));
    return (
      <Sec id="h-place" className="place-sec" title={t('lead.place.title')}>
        <div className="sempty-card">
          <Icon name="file-directory" size={16} />
          <p>{t('lead.place.chooseProject')}</p>
          <div className="place-pick">
            {homes.map((h, i) => (
              <button key={`${h.machine ?? ''}|${h.project}`} type="button" className="btn" data-setting={i === 0 ? PLACE_FIELD : undefined} onClick={() => setProject(h.project)}>
                {basename(h.project)}
                {shares(h) && <span className="sbar-local-tag" data-machine-badge>{h.machine}</span>}
              </button>
            ))}
          </div>
        </div>
      </Sec>
    );
  }
  const set = (operation: PlaceOp, text: string) => (setErr(false), void setPlace(core, shown, operation, text).catch(() => setErr(operation === 'account' ? 'account' : 'other')));
  // Ticket 1122 (ticket 543's rule): each row shows a reset while it differs from the core's default (ledger.rs Place).
  const reset = (label: string, changed: boolean, operation: PlaceOp, text: string) => <Reset t={t} label={label} show={!!place && changed} run={() => set(operation, text)} />;
  const failed = err === 'other' && <p className="place-err" role="status">{t('lead.way.failed')}</p>;
  const budget = place?.turn_budget ?? TURN_BUDGET_DEFAULT;
  const contextAt = place?.context_handover ?? CONTEXT_DEFAULT;
  const judge = place?.judge === undefined ? 'default' : place.judge === '' ? 'none' : 'custom';
  const paths = place?.review_paths ?? [];
  const openFile = () => void core.request({ op: 'task', operation: 'playbook-file', project: shown, text: '' }).then((r) => openInEditor(core, (r as { text: string }).text)).catch(() => setErr('other'));
  return (
    <Sec
      id="h-place"
      className="place-sec"
      title={t('lead.place.title')}
      scopeTag={basename(shown)}
      right={
        <button type="button" className="hbtn place-file" onClick={openFile}>
          <StrokeIcon name="ext" size={13} />
          {t('lead.rules.openFile')}
        </button>
      }
    >
      <Grp>{t('lead.rules.merging')}</Grp>
      <Row label={t('lead.rules.main')} desc={t('lead.rules.mainNote')} reset={reset(t('lead.rules.main'), place?.ask_main === false, 'main-ask', 'on')} control={<Switch checked={place?.ask_main !== false} label={t('lead.rules.main')} disabled={!place} onChange={(on) => set('main-ask', on ? 'on' : 'off')} />} />
      <Row label={t('lead.mergeAsk.group')} desc={t('lead.mergeAsk.note')} reset={reset(t('lead.mergeAsk.group'), place?.ask_merge === true, 'merge-ask', 'off')} control={<Switch checked={place?.ask_merge === true} label={t('lead.mergeAsk.group')} disabled={!place} onChange={(on) => set('merge-ask', on ? 'on' : 'off')} />} />
      <Grp>{t('lead.rules.checks')}</Grp>
      <Row
        label={t('lead.way.group')}
        desc={way && t(`lead.way.${way}Note`)}
        reset={reset(t('lead.way.group'), way !== 'auto', 'way', 'auto')}
        control={<Seg name="place-way" setting={PLACE_FIELD} value={way ?? null} label={t('lead.way.group')} onChange={(v) => set('way', v)} options={WAYS.map((w) => [w, t(`lead.way.${w}`)])} />}
      />
      <Row
        label={t('lead.rules.judge')}
        desc={t('lead.rules.judgeNote')}
        reset={reset(t('lead.rules.judge'), judge !== 'default', 'judge', 'default')}
        control={
          typing ? (
            <JudgeField t={t} start={place?.judge || place?.judge_found || ''} done={(text) => (setTyping(false), text !== null && set('judge', text.trim() ? text.trim() : ''))} />
          ) : (
            <Select value={judge} label={t('lead.rules.judge')} disabled={!place} onChange={(v) => (v === 'type' ? setTyping(true) : set('judge', v === 'none' ? '' : 'default'))}>
              <option value="default">{place?.judge_found ?? t('lead.rules.none')}</option>
              {place?.judge_found && <option value="none">{t('lead.rules.none')}</option>}
              {judge === 'custom' && <option value="custom">{place?.judge}</option>}
              {/* An action, not a value: it opens the field (the reset walk changes values only). */}
              <option value="type" data-action>
                {t('lead.rules.custom')}
              </option>
            </Select>
          )
        }
      />
      <Row
        label={t('lead.rules.paths')}
        desc={t('lead.way.pathsNote')}
        reset={reset(t('lead.rules.paths'), paths.length > 0, 'review-paths', '')}
        control={<Paths t={t} paths={paths} disabled={!place} onChange={(next) => set('review-paths', next.join('\n'))} />}
      />
      <Grp>{t('lead.rules.running')}</Grp>
      <Row
        label={t('lead.rules.unattended')}
        desc={t(place?.unattended === 'act' ? 'lead.rules.actNote' : 'lead.rules.cardNote')}
        reset={reset(t('lead.rules.unattended'), place?.unattended === 'act', 'unattended', 'card')}
        control={<Seg name="place-unattended" value={place ? (place.unattended ?? 'card') : null} label={t('lead.rules.unattended')} onChange={(v) => set('unattended', v)} options={[['card', t('lead.rules.card')], ['act', t('lead.rules.act')]]} />}
      />
      <Row label={t('lead.rules.small')} desc={t('lead.rules.smallNote')} reset={reset(t('lead.rules.small'), place?.small_fixes === false, 'small-fixes', 'on')} control={<Switch checked={place?.small_fixes !== false} label={t('lead.rules.small')} disabled={!place} onChange={(on) => set('small-fixes', on ? 'on' : 'off')} />} />
      <Row label={t('lead.rules.family')} desc={t('lead.rules.familyNote')} reset={reset(t('lead.rules.family'), place?.reviewer_family === false, 'reviewer-family', 'on')} control={<Switch checked={place?.reviewer_family !== false} label={t('lead.rules.family')} disabled={!place} onChange={(on) => set('reviewer-family', on ? 'on' : 'off')} />} />
      <Row label={t('lead.auto.group')} desc={t('lead.place.autoNote')} reset={reset(t('lead.auto.group'), place?.auto === false, 'auto', 'on')} control={<Switch checked={place?.auto !== false} label={t('lead.auto.group')} disabled={!place} onChange={(on) => set('auto', on ? 'on' : 'off')} />} />
      <Row
        label={t('lead.seats.group')}
        desc={place && t(place.seats === 'auto' ? 'lead.place.seatsAuto' : place.seats === 'edits' ? 'lead.place.seatsEdits' : 'lead.place.seatsAsk')}
        reset={reset(t('lead.seats.group'), place?.seats !== 'auto', 'grant', 'auto')}
        control={<Seg name="place-seats" value={place?.seats ?? null} label={t('lead.seats.group')} onChange={(v) => set('grant', v)} options={SEATS.map((s) => [s, t(`lead.seats.${s}Short`)])} />}
      />
      {labels.length > 0 && (
        <Row
          label={t('lead.account.group')}
          desc={t('lead.account.note')}
          why={err === 'account' && <p className="place-err" role="status">{t('lead.way.failed')}</p>}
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
      <Grp>{t('lead.rules.budget')}</Grp>
      <p className="place-quiet" data-seats-gone>
        <b>{t('lead.rules.seatsGone')}</b> {t('lead.rules.seatsGoneText')}
      </p>
      <Row
        setting="turn-budget"
        label={t('lead.rules.turns')}
        desc={t('lead.rules.turnsNote')}
        reset={reset(t('lead.rules.turns'), budget !== TURN_BUDGET_DEFAULT, 'turn-budget', String(TURN_BUDGET_DEFAULT))}
        control={
          <OptionalNumberStep
            t={t}
            name="place-turns"
            setting="turn-budget"
            label={t('lead.rules.turns')}
            value={budget}
            defaultValue={TURN_BUDGET_DEFAULT}
            min={TURN_BUDGET_MIN}
            max={TURN_BUDGET_MAX}
            step={10}
            disabled={!place}
            onSave={(n) => set('turn-budget', n === 0 ? 'none' : String(n))}
          />
        }
        why={failed}
      />
      <Row
        setting="context-handover"
        label={t('lead.rules.contextAt')}
        desc={t('lead.rules.contextAtNote')}
        reset={reset(t('lead.rules.contextAt'), contextAt !== CONTEXT_DEFAULT, 'context-handover', String(CONTEXT_DEFAULT))}
        control={
          <OptionalNumberStep
            t={t}
            name="place-context"
            setting="context-handover"
            label={t('lead.rules.contextAt')}
            value={contextAt}
            defaultValue={CONTEXT_DEFAULT}
            min={CONTEXT_MIN}
            max={CONTEXT_MAX}
            step={5}
            unit="%"
            disabled={!place}
            onSave={(n) => set('context-handover', n === 0 ? 'none' : String(n))}
          />
        }
      />
      <Grp>{t('lead.rules.atOnce')}</Grp>
      {/* Lead structure m5 F4: no seat number to set. One writer per task is a core rule with no switch. */}
      <Row
        label={t('lead.rules.writers')}
        desc={t('lead.rules.writersNote')}
        control={
          <span className="place-enforced">
            <StrokeIcon name="lock" size={12} />
            {t('lead.rules.writersOn')}
          </span>
        }
      />
      <Row
        label={t('lead.rules.heavy')}
        desc={t('lead.rules.heavyNote')}
        reset={reset(t('lead.rules.heavy'), !!place?.one_heavy, 'heavy', 'auto')}
        control={<Seg name="place-heavy" value={place ? (place.one_heavy ? 'one' : 'auto') : null} label={t('lead.rules.heavy')} onChange={(v) => set('heavy', v)} options={[['auto', t('lead.rules.heavyAuto')], ['one', t('lead.rules.heavyOne')]]} />}
      />
      <div className="place-always" role="note">
        <StrokeIcon name="lock" size={14} />
        <span>
          <b>{t('lead.rules.always')}</b> {t('lead.rules.alwaysText')}
        </span>
        <span className="place-always-off">{t('lead.rules.alwaysOff')}</span>
      </div>
      <p className="place-quiet">{t('lead.rules.outbox')}</p>
      <p className="place-quiet">{t('lead.place.quiet')}</p>
    </Sec>
  );
}

/** Compact numeric stepper with blank/0 = off and an inline None toggle matching Settings kit styling. */
function OptionalNumberStep({
  t,
  name,
  setting,
  label,
  value,
  defaultValue,
  min,
  max,
  step,
  unit,
  disabled,
  onSave,
}: {
  t: T;
  name: string;
  setting: string;
  label: string;
  value: number;
  defaultValue: number;
  min: number;
  max: number;
  step: number;
  unit?: string;
  disabled: boolean;
  onSave: (v: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [badInput, setBadInput] = useState(false);
  const savedText = value === 0 ? '' : String(value);
  const shown = draft ?? savedText;
  const trimmed = shown.trim();
  const parsed = trimmed === '' ? 0 : Number(trimmed);
  const valid =
    !badInput &&
    (trimmed === '' ||
      (Number.isInteger(parsed) && (parsed === 0 || (parsed >= min && parsed <= max))));
  const currentNum =
    !badInput && draft !== null && trimmed !== '' && Number.isInteger(parsed) && parsed >= min && parsed <= max
      ? parsed
      : value;

  const commit = (raw: string) => {
    if (badInput) return;
    const s = raw.trim();
    if (s === '' || s === '0') {
      setDraft(null);
      setBadInput(false);
      if (value !== 0) onSave(0);
      return;
    }
    const n = Number(s);
    if (!Number.isInteger(n) || n < min || n > max) {
      return;
    }
    setDraft(null);
    setBadInput(false);
    if (n !== value) onSave(n);
  };

  const stepBy = (delta: number) => {
    setDraft(null);
    setBadInput(false);
    if (currentNum === 0) {
      if (delta > 0) onSave(defaultValue);
      return;
    }
    const next = Math.min(max, Math.max(min, currentNum + delta));
    if (next !== value) onSave(next);
  };

  const rangeHint = `${min}–${max}${unit ?? ''}`;
  return (
    <div
      className="place-num-ctl"
      onMouseDown={(e) => {
        if ((e.target as HTMLElement).closest('.sstep > button')) e.preventDefault();
      }}
    >
      <StepBox
        t={t}
        label={label}
        unit={value > 0 || trimmed !== '' ? unit : undefined}
        down={!disabled && currentNum > min ? () => stepBy(-step) : null}
        up={!disabled && (currentNum === 0 || currentNum < max) ? () => stepBy(step) : null}
      >
        <input
          {...PLAIN}
          type="number"
          inputMode="numeric"
          name={name}
          data-setting={setting}
          aria-label={label}
          min={min}
          max={max}
          step={1}
          disabled={disabled}
          placeholder={t('lead.rules.none')}
          value={shown}
          aria-invalid={!valid}
          title={rangeHint}
          onInput={(e) => {
            setBadInput(e.currentTarget.validity.badInput);
            setDraft(e.currentTarget.value);
          }}
          onChange={(e) => {
            setBadInput(e.target.validity.badInput);
            setDraft(e.target.value);
          }}
          onBlur={(e) => {
            const isBad = badInput || e.currentTarget.validity.badInput;
            if (isBad || (draft !== null && draft.trim() === '')) {
              setDraft(null);
              setBadInput(false);
              if (e.currentTarget.validity.badInput) e.currentTarget.value = savedText;
              return;
            }
            if (draft !== null) {
              if (valid) commit(draft);
              else {
                setDraft(null);
                setBadInput(false);
              }
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
              e.preventDefault();
              commit(shown);
            } else if (e.key === 'Escape' && !e.nativeEvent.isComposing && (draft !== null || badInput)) {
              e.stopPropagation();
              setDraft(null);
              setBadInput(false);
              if (e.currentTarget.validity.badInput) e.currentTarget.value = savedText;
            }
          }}
        />
      </StepBox>
      <button
        type="button"
        className={`place-off-btn${value === 0 ? ' is-off' : ''}`}
        data-off-toggle
        aria-label={`${label}: ${t('lead.rules.none')}`}
        aria-pressed={value === 0}
        disabled={disabled}
        onClick={() => {
          setDraft(null);
          setBadInput(false);
          onSave(value === 0 ? defaultValue : 0);
        }}
      >
        {t('lead.rules.none')}
      </button>
    </div>
  );
}

/** A group's small heading inside the card (mockup F2). */
const Grp = ({ children }: { children: string }) => (
  <div className="place-grp" role="heading" aria-level={3}>
    {children}
  </div>
);

/** Required review paths: the list, each with its remove, and Add path's one-line field (Enter adds, Esc leaves). */
function Paths({ t, paths, disabled, onChange }: { t: T; paths: string[]; disabled: boolean; onChange: (next: string[]) => void }) {
  const [adding, setAdding] = useState(false);
  const [text, setText] = useState('');
  const add = () => {
    const p = text.trim().replace(/^\.\//, '');
    // The core takes at most 20 paths inside the project (ledger/ops.rs `rule`): a path outside it is not added.
    if (p && !p.startsWith('/') && !p.split('/').includes('..') && !paths.includes(p) && paths.length < 20) onChange([...paths, p]);
    setText('');
    setAdding(false);
  };
  return (
    <div className="place-paths">
      {paths.length === 0 && !adding && <span className="dim">{t('lead.rules.none')}</span>}
      {paths.map((p) => (
        <span key={p} className="place-path">
          <code>{p}</code>
          <button type="button" aria-label={t('lead.rules.pathRemove', { path: p })} onClick={() => onChange(paths.filter((x) => x !== p))}>
            <Icon name="x" size={10} />
          </button>
        </span>
      ))}
      {adding ? (
        <input {...PLAIN}
          autoFocus
          className="place-path-in"
          aria-label={t('lead.rules.pathField')}
          placeholder="src/auth/"
          maxLength={200}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onBlur={add}
          onKeyDown={(e) => {
            if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
            if (e.key === 'Enter') add();
            else if (e.key === 'Escape') (e.stopPropagation(), setText(''), setAdding(false));
          }}
        />
      ) : (
        <button type="button" className="btn sm" disabled={disabled} onClick={() => setAdding(true)}>
          <Icon name="plus" size={12} />
          {t('lead.rules.pathAdd')}
        </button>
      )}
    </div>
  );
}

/** Judge's Custom…: one command line (Enter keeps it, Esc leaves it as it was). The core stores it as the user's judge;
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
      // Leaving the field as it opened (Custom… picked, nothing typed) changes nothing, as Esc: it is no new judge.
      onBlur={() => done(text.trim() === start.trim() ? null : text)}
      onKeyDown={(e) => {
        if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
        if (e.key === 'Enter') done(text.trim() === start.trim() ? null : text);
        else if (e.key === 'Escape') (e.stopPropagation(), done(null));
      }}
    />
  );
}
