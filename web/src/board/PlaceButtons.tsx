import { useEffect, useRef, useState } from 'react';
import { composing } from '../keys';
import type { T } from './Board';
import type { Placement } from './road';
import type { Road } from './useRoad';

const REASONS = ['board.road.back.case', 'board.road.back.ask'] as const;

/** What the user can do with a card of the plan, in its detail. `place` is missing for a task outside every stage. `waiting`: the
 *  cards to do of its stage, in order. `onGone`: the pressed button is gone, so the focus needs another place. While a write runs
 *  the lock of the plan refuses a press; the buttons stay enabled, because a disabled one loses the focus. */
export function PlaceButtons({ t, road, id, title, place, waiting, failed, onGone }: { t: T; road: Pick<Road, 'saving' | 'stages' | 'place'>; id: string; title: string; place?: Placement; waiting: string[]; failed?: boolean; onGone: () => void }) {
  const [asking, setAsking] = useState(false);
  const notNow = useRef<HTMLButtonElement>(null);
  // Looked at after the drawing: only then is a button gone.
  const [left, setLeft] = useState<{ step: boolean } | null>(null);
  useEffect(() => {
    if (!left) return;
    if (!left.step) notNow.current?.focus();
    else if (!document.activeElement || document.activeElement === document.body) onGone();
    setLeft(null);
  }, [left, onGone]);
  if (place?.bucket === 'done') return null;
  const others = place?.stage.cards.map((e) => e.card.id).filter((x) => x !== id) ?? [];
  const at = waiting.indexOf(id);
  const off = road.saving || undefined;
  const send = async (step: string[], label: string) => {
    if (!(await road.place(id, step, label))) return;
    setAsking(false);
    setLeft({ step: true });
  };
  const cancel = () => (setAsking(false), setLeft({ step: false }));
  /** `before`: the cards that follow the new place; the core takes the nearest one that is still there. */
  const move = (stage: string, before: string[]) =>
    place
      ? send(['place', id, JSON.stringify({ stage, before })], stage === place.stage.name ? t('board.road.moved.here', { title }) : t('board.road.moved', { title, stage }))
      : send(['link', id, stage], t('board.road.placed', { title, stage }));
  if (asking) {
    return (
      <div
        className="road-place"
        role="group"
        aria-label={t('board.road.back')}
        onKeyDown={(e) => {
          if (e.key !== 'Escape' || composing(e.nativeEvent)) return;
          e.preventDefault();
          e.stopPropagation();
          cancel();
        }}
      >
        <b>{t('board.road.back')}</b>
        {REASONS.map((k, i) => (
          <button type="button" className="bdbtn" key={k} autoFocus={i === 0} aria-disabled={off} onClick={() => void send(['defer', id, t(k)], t('board.road.deferred.done', { title }))}>
            {t(k)}
          </button>
        ))}
        <button type="button" className="bdbtn" onClick={cancel}>
          {t('board.card.cancel')}
        </button>
      </div>
    );
  }
  return (
    <div className="road-place">
      {place && at > 0 && (
        <button type="button" className="bdbtn" aria-disabled={off} onClick={() => void move(place.stage.name, others.slice(others.indexOf(waiting[at - 1])))}>
          {t('board.road.up')}
        </button>
      )}
      {place && at >= 0 && at < waiting.length - 1 && (
        <button type="button" className="bdbtn" aria-disabled={off} onClick={() => void move(place.stage.name, others.slice(others.indexOf(waiting[at + 1]) + 1))}>
          {t('board.road.down')}
        </button>
      )}
      {road.stages.length > (place ? 1 : 0) && (
        <select className="bdbtn" aria-label={t('board.road.to.label')} aria-disabled={off} value="" onChange={(e) => void move(e.target.value, [])}>
          <option value="">{t('board.road.to')}</option>
          {road.stages.filter((s) => s !== place?.stage).map((s) => (
            <option key={s.name}>{s.name}</option>
          ))}
        </select>
      )}
      {place?.deferred && (
        <button type="button" className="bdbtn" aria-disabled={off} onClick={() => void send(['resume', id], t('board.road.resumed.done', { title }))}>
          {t('board.road.resume')}
        </button>
      )}
      {(at >= 0 || (!!place && !place.deferred && place.bucket === 'attention' && !place.failed && !failed)) && (
        <button type="button" className="bdbtn" ref={notNow} aria-disabled={off} onClick={() => setAsking(true)}>
          {t('board.road.deferred')}
        </button>
      )}
    </div>
  );
}
