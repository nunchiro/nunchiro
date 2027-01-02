import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { Icon } from '../icons/Icon';
import { composing } from '../keys';
import type { T } from './Board';
import { CardDecided } from './CardDetailExtras';
import type { Placement } from './road';
import { isTypingTarget } from './shortcuts';
import { ALL_TABS, DetailTabs, type DetailTab } from './WatchDetail';

/** The detail of a card that lives only in the plan: an idea, or a task that is no longer in the ledger. */
export function PlanDetail({ t, place, order, now, onClose, onDecide, mac, children }: {
  t: T;
  place: Placement;
  order: ReactNode;
  now: number;
  onClose: () => void;
  onDecide?: (text: string) => Promise<void>;
  /** The other Mac that keeps this card. */
  mac?: string;
  children: ReactNode;
}) {
  const { entry: { card, state }, stage } = place;
  const panel = useRef<HTMLElement>(null);
  const uid = useId();
  const [tab, setTab] = useState<DetailTab>('details');
  useLayoutEffect(() => panel.current?.focus({ preventScroll: true }), [card.id]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented || isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
      if (document.querySelector('[role="menu"], [role="alertdialog"], dialog[open]')) return;
      if ([...document.querySelectorAll('[role="dialog"]')].some((d) => !d.contains(panel.current))) return;
      e.preventDefault();
      onClose();
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [onClose]);
  const panelOf = (x: DetailTab) => ({ role: 'tabpanel', id: `${uid}-${x}`, 'aria-labelledby': `${uid}-${x}-tab`, hidden: tab !== x });
  return (
    <aside ref={panel} tabIndex={-1} className="wdetail" role="complementary" aria-label={t('board.watch.detail')}>
      <header className="wdh">
        <h2 title={card.title}>{card.title}</h2>
        <button type="button" className="wdx" aria-label={t('board.watch.close')} title={t('board.watch.close')} onClick={onClose}>
          <Icon name="x" />
        </button>
      </header>
      <DetailTabs t={t} tab={tab} onTab={setTab} uid={uid} tabs={ALL_TABS} />
      <div {...panelOf('details')} className="wdb">
        <span className="dim">{state === 'idea' || state === 'done' || state === 'merged' ? stage.name : `${stage.name} · ${t(`board.road.${state}`)}`}</span>
        {card.note?.split('\n').map((line, i) => line && <span key={i}>{line}</span>)}
        {place.deferred && <span>{t('board.road.deferred')}{card.not_now && `: ${card.not_now}`}</span>}
        {order}
        {mac && <span className="dim">{t('board.road.laneMac', { mac })}</span>}
        {state === 'idea' && !mac && <CardDecided t={t} now={now} notes={[]} onWrite={onDecide} />}
      </div>
      <div {...panelOf('history')} className="wdb wdb-hist">
        <p className="dim wd-empty">{t('board.road.detail.nothing')}</p>
      </div>
      <div {...panelOf('terminal')} className="wdb wdb-term">
        <p className="dim wd-empty">{t('board.road.detail.noAgent')}</p>
      </div>
      <div {...panelOf('conversation')} className="wdb wdb-conv">
        <p className="dim wd-empty">{t('board.road.detail.noMessages')}</p>
      </div>
      <footer className="wdf">{children}</footer>
    </aside>
  );
}
