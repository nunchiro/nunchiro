import type { ReactNode } from 'react';
import type { T } from './Board';
import { ColIcon } from './Columns';
import { RelationsIcon } from './ProjectRoad';
import { Relations } from './Relations';
import { counts, RoadCardContext, type Placement } from './road';

const PauseIcon = () => (
  <span className="bcol-ic" data-col-icon="deferred" aria-hidden="true">
    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" focusable="false">
      <path d="M6 4v8M10 4v8" />
    </svg>
  </span>
);

/** A card of the plan. `children`: the Board's own card of a live task; without one (an idea, an old task) the plan's words stand here, and its title opens them. */
export function RoadCard({ t, place, showStage, id, open, onOpen, onJump, draggable, dragging, drop, children }: { t: T; place: Placement; showStage: boolean; id: string; open: boolean; onOpen: () => void; /** Opens another card by its key; missing: the relations are off. */ onJump?: (card: string) => void; draggable?: boolean; dragging?: boolean; drop?: 'before' | 'after'; children: ReactNode }) {
  const { entry: { card, state }, position, stage } = place;
  const [label, sentence] = card.note?.split('\n') ?? [];
  const outcome = state === 'idea' || state === 'done' || state === 'merged' ? null : t(`board.road.${state}`);
  const active = counts(place);
  const firsts = !onJump ? place.first.filter(active) : [];
  const waiters = !onJump ? place.then.filter(active).length : 0;
  const after = firsts.length ? t('board.road.rel.after', { names: firsts.map((r) => r.title).join(t('board.road.rel.and')) }) : null;
  const numbered = !showStage && !place.deferred && position != null && place.bucket === 'next';
  return (
    <>
      {place.firstDeferred && <strong className="road-divider">{t('board.road.deferred')}</strong>}
      <div
        className="road-card"
        data-road-id={card.id}
        data-stage={stage.name}
        data-deferred={place.deferred ? 'true' : undefined}
        data-draggable={draggable ? 'true' : undefined}
        data-road-dragging={dragging ? 'true' : undefined}
        data-road-drop={drop}
      >
        {showStage && (
          <div className="road-meta">
            {position && <b>{position}</b>}
            <span>{stage.name}</span>
          </div>
        )}
        {onJump && <Relations t={t} place={place} side="first" onJump={onJump} />}
        {children ? (
          <RoadCardContext.Provider value={{ place, showStage }}>{children}</RoadCardContext.Provider>
        ) : (
          <>
            <button type="button" className="road-open" data-card={id} data-done={place.bucket === 'done' || undefined} title={sentence} aria-expanded={open} onClick={onOpen}>
              {place.deferred ? <PauseIcon /> : numbered ? <i className="road-num" aria-hidden="true">{position}</i> : <ColIcon kind={place.bucket === 'done' ? 'done' : 'todo'} />}
              {card.title}
            </button>
            {label && <span>{label}</span>}
            {/* Among all stages a card stays small; its sentence is read in its stage. */}
            {sentence && (!showStage || !label) && <span>{sentence}</span>}
            {outcome && <span>{outcome}</span>}
          </>
        )}
        {place.deferred && card.not_now && <span>{card.not_now}</span>}
        {after && <span className="road-after">{after}</span>}
        {waiters > 0 && (
          <span className="road-waiters">
            <RelationsIcon />
            {t(waiters === 1 ? 'board.road.rel.wait.one' : 'board.road.rel.wait.other', { n: waiters })}
          </span>
        )}
        {onJump && <Relations t={t} place={place} side="then" onJump={onJump} />}
      </div>
    </>
  );
}
