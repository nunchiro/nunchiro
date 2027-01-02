import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { composing } from '../keys';
import { useFleet } from '../machines/fleet';
import { PLAIN } from '../plainText';
import type { T } from './Board';
import { sendsStages } from './peerRoads';
import { ColIcon } from './Columns';
import { CARD_CHANGED, type Stage, type roadCards } from './road';
import { base } from './tasks';
import type { Road } from './useRoad';
import { bucketWord } from './WatchGrid';
import './road.css';

type Progress = ReturnType<typeof roadCards>['progress'];
type Props = { road: Road; t: T };

export const doneCount = (t: T, s: Stage) => t('board.road.progress', { n: s.landed, total: s.cards.length });
export const stageCount = (t: T, s: Stage) =>
  s.kind === 'later' && s.cards.every((c) => c.state === 'idea')
    ? t(s.cards.length === 1 ? 'board.road.idea.one' : 'board.road.idea.other', { n: s.cards.length })
    : doneCount(t, s);
export const stopLabel = (t: T, s: Stage, attention = 0) =>
  [s.name, stageCount(t, s), attention > 0 && bucketWord(t, 'attention')].filter(Boolean).join(', ');

/** One stage's progress ring: shared by the project road and the compact lane road in All projects. */
export function StopRing({ stage, index, progress, style }: { stage: Stage; index: number; progress?: { working: number; attention: number }; style?: CSSProperties }) {
  const later = stage.kind === 'later';
  const n = stage.cards.length;
  const done = n ? stage.landed / n : 0;
  const { working = 0, attention = 0 } = progress ?? {};
  return (
    <svg className="road-ring" viewBox="0 0 34 34" style={style} aria-hidden>
      <circle className="road-center" cx="17" cy="17" r="17" />
      <g fill="none" strokeWidth="3" transform="rotate(-90 17 17)">
        <circle cx="17" cy="17" r="14.5" stroke="var(--line)" strokeDasharray={later ? '2.5 3.6' : undefined} />
        {!later && done > 0 && <circle cx="17" cy="17" r="14.5" pathLength="1" stroke="var(--ok)" strokeDasharray={`${done} 1`} />}
        {!later && working > 0 && <circle cx="17" cy="17" r="14.5" pathLength="1" stroke="var(--run)" strokeDasharray={`${working / n} 1`} strokeDashoffset={-done} />}
      </g>
      {!later && <text x="17" y="17" dy=".36em" textAnchor="middle">{index + 1}</text>}
      {attention > 0 && <circle cx="30" cy="5" r="5" fill="var(--you)" stroke="var(--panel)" />}
    </svg>
  );
}

/** Branch mark for the Relations toggle and the card's off-state waiter count. */
export const RelationsIcon = () => (
  <svg className="road-rel-ic" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" aria-hidden="true">
    <circle cx="4" cy="4" r="2" />
    <circle cx="12" cy="12" r="2" />
    <path d="M4 6c0 5 3 6 6 6" />
  </svg>
);

/** The stages as stops on a line. Safety stands beside the line; the last stretch, to Later, is dotted. */
function Stops({ road, t, progress, dropStage, relStages }: Props & { progress?: Progress; dropStage?: string; relStages?: ReadonlySet<string> }) {
  const stops = road.stages.filter((s) => s.kind !== 'safety');
  // The large road bends a little, as in the approved picture. The small one is straight.
  const y = (i: number) => (!road.expanded ? 0 : stops[i].kind === 'later' ? 8 : i % 2 ? 0 : i % 4 ? 12 : 10);
  return (
    <div className="road-stops" data-selected={road.stage ? 'true' : undefined}>
      {stops.map((s, i) => {
        const later = s.kind === 'later';
        const count = stageCount(t, s);
        const active = s === road.stage;
        const p = progress?.get(s);
        const says = stopLabel(t, s, p?.attention ?? 0);
        const [from, to] = [i ? y(i - 1) + 17 : 17, y(i) + 17];
        return (
          <button
            type="button"
            key={s.name}
            className="road-stop"
            data-stage={s.name}
            data-road-drop={dropStage === s.name ? 'stage' : undefined}
            data-rel-stage={relStages?.has(s.name) ? 'true' : undefined}
            aria-pressed={active}
            aria-label={says}
            title={says}
            onClick={() => road.select(active ? undefined : s.name)}
          >
            <span className="road-track">
              <StopRing stage={s} index={i} progress={p} style={{ top: `${(y(i) / 46) * 100}%` }} />
              <svg className="road-line" viewBox="0 0 100 46" preserveAspectRatio="none" aria-hidden>
                <path d={`M0 ${from} C50 ${from} 50 ${to} 100 ${to}`} strokeDasharray={later ? '1 8' : undefined} />
              </svg>
            </span>
            <span className="road-label">{s.name}</span>
            {road.expanded && <small>{count}</small>}
          </button>
        );
      })}
    </div>
  );
}

const NAME_MAX = 64; // the core's limit, in characters

/** "+ Stage", or Rename for the chosen stage; a press opens the field in its place. */
function StageName({ road, t, project }: Props & { project: string }) {
  const own = road.stage?.name;
  const [draft, setDraft] = useState<{ project: string; of?: string; text: string; bad?: boolean } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const [back, setBack] = useState(false); // the field closed: its button takes the focus
  useEffect(() => {
    if (back) (setBack(false), button.current?.focus());
  }, [back]);
  const close = () => (setDraft(null), setBack(true), road.update({ refused: undefined }));
  // A draft belongs to the project and stage it was opened for.
  if (!draft || draft.project !== project || draft.of !== own) {
    return (
      <button type="button" ref={button} disabled={road.saving} onClick={() => (road.update({ refused: undefined }), setDraft({ project, of: own, text: own ?? '' }))}>
        {t(own ? 'board.edit.rename' : 'board.road.add')}
      </button>
    );
  }
  const submit = async () => {
    const name = draft.text.trim();
    if (!name || [...name].length > NAME_MAX || road.stages.some((s) => s !== road.stage && s.name === name)) return setDraft({ ...draft, bad: true });
    if (name === own || (await road.save(name, own ? `${own} → ${name}` : `${t('board.road.add')} · ${name}`))) close();
  };
  return (
    <form
      onSubmit={(e) => (e.preventDefault(), void submit())}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || composing(e.nativeEvent)) return;
        e.preventDefault();
        e.stopPropagation();
        close();
      }}
    >
      <input {...PLAIN} autoFocus aria-label={t('board.road.name')} aria-invalid={draft.bad} value={draft.text} readOnly={road.saving} onFocus={(e) => e.target.select()} onChange={(e) => setDraft({ project, of: own, text: e.target.value })} />
      <button type="submit" disabled={road.saving}>{t('board.card.save')}</button>
      <button type="button" disabled={road.saving} onClick={close}>{t('board.card.cancel')}</button>
      {draft.bad && <span role="alert">{t('board.road.invalid')}</span>}
    </form>
  );
}

/** The plan of the chosen project above its Board. A project without stages gets one line; an older core has no plans, and nothing is drawn. */
export function ProjectRoad({ road, t, project, progress, related, dropStage, relStages }: Props & { project: string; progress?: Progress; /** Some cards need each other. */ related?: boolean; dropStage?: string; relStages?: ReadonlySet<string> }) {
  const { stages, stage, expanded } = road;
  const { machines } = useFleet();
  const expandBtn = useRef<HTMLButtonElement>(null);
  const [focusExpand, setFocusExpand] = useState(false);
  useEffect(() => {
    if (!focusExpand) return;
    setFocusExpand(false);
    expandBtn.current?.focus();
  }, [focusExpand]);
  const toggleExpanded = (next: boolean) => {
    setFocusExpand(true);
    road.update({ expanded: next });
  };
  const others = machines.filter((m) => !m.local && !sendsStages(m) && Object.hasOwn(m.projects, project)).map((m) => m.name);
  const trouble = road.refused ?? road.error ?? road.plan?.repair_error;
  if (!road.plan && !trouble && !road.notice) return null;
  const safety = stages.find((s) => s.kind === 'safety');
  const hasStops = stages.some((s) => s !== safety);
  return (
    <section className="road" aria-label={base(project)} data-expanded={!!expanded}>
      {trouble && (
        <details className="road-trouble">
          <summary>{t(road.refused === CARD_CHANGED ? 'board.road.changed' : road.refused ? 'board.road.failed' : road.error ? 'board.road.unreadable' : 'board.road.trouble')}</summary>
          {trouble}
        </details>
      )}
      {road.notice && <p className="road-notice" role="status">{road.notice}</p>}
      {hasStops && (
        <div className="road-path">
          <Stops road={road} t={t} progress={progress} dropStage={dropStage} relStages={relStages} />
          {!expanded && (
            <button ref={expandBtn} type="button" className="road-expand" aria-expanded={false} onClick={() => toggleExpanded(true)}>
              {t('board.road.more')}
            </button>
          )}
        </div>
      )}
      {road.plan && (
        <div className="road-goal" data-stage={stage?.name}>
          <b>{!stages.length ? base(project) : (stage?.name ?? t('board.road.all'))}</b>
          <StageName key={project} road={road} t={t} project={project} />
          <span className="road-purpose">{stage ? stage.goal : t(!stages.length ? 'board.road.empty' : related && !road.plain ? 'board.road.hint.rel' : 'board.road.hint')}</span>
          {stage && (
            <button type="button" onClick={() => road.select()}>
              {t('board.road.show')}
            </button>
          )}
          {safety && (
            <button
              type="button"
              className="road-safety"
              data-stage={safety.name}
              data-road-drop={dropStage === safety.name ? 'stage' : undefined}
              data-rel-stage={relStages?.has(safety.name) ? 'true' : undefined}
              aria-pressed={safety === stage}
              onClick={() => road.select(safety === stage ? undefined : safety.name)}
            >
              <ColIcon kind="needs_decision" />
              {safety.name} {t('board.road.of', { n: safety.landed, total: safety.cards.length })}
            </button>
          )}
          {hasStops && expanded && (
            <button ref={expandBtn} type="button" className="road-expand" aria-expanded={true} onClick={() => toggleExpanded(false)}>
              {t('board.road.less')}
            </button>
          )}
          {related && (
            <button type="button" className="road-relations" aria-pressed={!road.plain} title={t('board.road.rel.tip')} onClick={() => road.update({ plain: !road.plain })}>
              <RelationsIcon />
              {t('board.road.rel')}
            </button>
          )}
        </div>
      )}
      {road.plan && others.length > 0 && <p className="road-macs">{t('board.road.macs', { mac: machines.find((m) => m.local)?.name ?? t('machines.v25.thisMac'), others: others.join(', ') })}</p>}
    </section>
  );
}
