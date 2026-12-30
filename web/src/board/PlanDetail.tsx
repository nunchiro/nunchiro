import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react';
import { Icon } from '../icons/Icon';
import { composing } from '../keys';
import type { T } from './Board';
import type { Placement } from './road';
import { isTypingTarget } from './shortcuts';

/** The detail of a card that lives only in the plan: an idea, or a task that is no longer in the ledger. */
export function PlanDetail({ t, place, order, onClose, children }: { t: T; place: Placement; order: ReactNode; onClose: () => void; children: ReactNode }) {
  const { entry: { card, state }, stage } = place;
  const panel = useRef<HTMLElement>(null);
  useLayoutEffect(() => panel.current?.focus({ preventScroll: true }), [card.id]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented || document.querySelector('[role="menu"], [role="dialog"], [role="alertdialog"]') || isTypingTarget(e.target)) return;
      e.preventDefault();
      onClose();
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [onClose]);
  return (
    <aside ref={panel} tabIndex={-1} className="wdetail" role="complementary" aria-label={t('board.watch.detail')}>
      <header className="wdh">
        <h2 title={card.title}>{card.title}</h2>
        <button type="button" className="wdx" aria-label={t('board.watch.close')} title={t('board.watch.close')} onClick={onClose}>
          <Icon name="x" />
        </button>
      </header>
      <div className="wdb">
        <span className="dim">{state === 'idea' || state === 'done' || state === 'merged' ? stage.name : `${stage.name} · ${t(`board.road.${state}`)}`}</span>
        {card.note?.split('\n').map((line, i) => line && <span key={i}>{line}</span>)}
        {place.deferred && <span>{t('board.road.deferred')}: {card.not_now}</span>}
        {order}
      </div>
      <footer className="wdf">{children}</footer>
    </aside>
  );
}
