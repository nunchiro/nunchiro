import type { ReactNode } from 'react';
import type { T } from './Board';
import { ColIcon } from './Columns';
import { Relations } from './Relations';
import type { Placement } from './road';

/** A card of the plan. `children`: the Board's own card of a live task; without one (an idea, an old task) the plan's words stand here, and its title opens them. */
export function RoadCard({ t, place, showStage, id, open, onOpen, onJump, children }: { t: T; place: Placement; showStage: boolean; id: string; open: boolean; onOpen: () => void; /** Opens another card by its key; missing: the relations are off. */ onJump?: (card: string) => void; children: ReactNode }) {
  const { entry: { card, state }, position, stage } = place;
  const [label, sentence] = card.note?.split('\n') ?? [];
  const outcome = state === 'idea' || state === 'done' || state === 'merged' ? null : t(`board.road.${state}`);
  return (
    <>
      {place.firstDeferred && <strong className="road-divider">{t('board.road.deferred')}</strong>}
      <div className="road-card">
        {(showStage || position) && (
          <div className="road-meta">
            {position && <b>{position}</b>}
            {showStage && <span>{stage.name}</span>}
          </div>
        )}
        {onJump && <Relations t={t} place={place} side="first" onJump={onJump} />}
        {children || (
          <>
            <button type="button" className="road-open" data-card={id} data-done={place.bucket === 'done' || undefined} title={sentence} aria-expanded={open} onClick={onOpen}>
              <ColIcon kind={place.bucket === 'done' ? 'done' : 'todo'} />
              {card.title}
            </button>
            {label && <span>{label}</span>}
            {/* Among all stages a card stays small; its sentence is read in its stage. */}
            {sentence && (!showStage || !label) && <span>{sentence}</span>}
            {outcome && <span>{outcome}</span>}
          </>
        )}
        {place.deferred && <span>{card.not_now}</span>}
        {onJump && <Relations t={t} place={place} side="then" onJump={onJump} />}
      </div>
    </>
  );
}
