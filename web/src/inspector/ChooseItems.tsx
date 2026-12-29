// The list behind "Choose items": every item with a handle, two arrows and a switch. The state line has no switch, and
// what a session must say in any case (Inspector.tsx) is not in the list.
import { useState, type PointerEvent as ReactPointerEvent } from 'react';
import { Icon } from '../icons/Icon';
import type { Key } from '../i18n';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { currentFeature, defineSetting } from '../settings/useFeatureSetting';
import type { T } from '../tree/state';
import { ITEMS, known, readItems, writeItems, type Item, type Stored } from './items';
import { Ico } from './Parts';

export const ITEMS_SETTING = defineSetting<Stored>('inspector.items', {}, (v) => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Stored) : undefined));
const NAME: Record<Item, Key> = { folder: 'inspector.item.folder', editor: 'inspector.item.editor', git: 'inspector.item.git', lineage: 'inspector.lineage', context: 'inspector.context', tools: 'inspector.tools', schedules: 'schedule.title' };

export function ChooseItems({ stored, save, done, t }: { stored: Stored; save: (v: Stored) => void; done: () => void; t: T }) {
  const { order, off } = readItems(stored);
  const items = order.filter(known);
  const hidden = off.filter(known);
  const [drag, setDrag] = useState<{ id: Item; over: Item | null } | null>(null);
  /** Reads the choice as it is now: a key may have changed it while the pointer held an item. */
  const put = (id: Item, at: (items: Item[]) => number) => {
    const now = currentFeature(ITEMS_SETTING);
    const was = readItems(now);
    const all = was.order.filter(known);
    const rest = all.filter((x) => x !== id);
    save(writeItems(now, [...rest.slice(0, at(all)), id, ...rest.slice(at(all))], was.off.filter(known)));
  };
  /** An arrow that has reached the end is disabled and drops the focus: the other arrow of the row takes it. */
  const step = (id: Item, to: number, arrow: HTMLButtonElement) => {
    put(id, () => to);
    requestAnimationFrame(() => arrow.disabled && arrow.parentElement?.querySelector<HTMLElement>('[data-arrow]:enabled')?.focus());
  };
  // Pointer events, as the Board's column list: WebKit's HTML drag and drop is the least dependable.
  const grab = (id: Item) => (e: ReactPointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const at = (p: PointerEvent) => (document.elementFromPoint(p.clientX, p.clientY)?.closest<HTMLElement>('[data-choose]')?.dataset.choose as Item | undefined) ?? null;
    const move = (p: PointerEvent) => setDrag({ id, over: at(p) });
    const end = (p: PointerEvent) => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', end);
      setDrag(null);
      const over = p.type === 'pointercancel' ? null : at(p);
      if (over && over !== id) put(id, (all) => all.indexOf(over));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
  };
  return (
    <div className="insp-choose" role="group" aria-label={t('inspector.items')}>
      <div className="insp-target">
        <b className="insp-grow">{t('inspector.items')}</b>
        <button type="button" className="btn sm" onClick={() => save(writeItems(stored, ITEMS, []))}>
          {t('inspector.items.reset')}
        </button>
        <button type="button" className="btn p sm" autoFocus onClick={done}>
          {t('inspector.items.done')}
        </button>
      </div>
      <div className="insp-line insp-still">
        <Ico>
          <StrokeIcon name="lock" size={14} />
        </Ico>
        <span>
          {t('inspector.item.state')} <small>{t('inspector.items.always')}</small>
        </span>
      </div>
      <ul className="insp-list">
        {items.map((id, i) => {
          const name = t(NAME[id]);
          return (
            <li key={id} className="insp-row" data-choose={id} data-dragging={drag?.id === id || undefined} data-drop={(drag && drag.over === id && drag.id !== id && (items.indexOf(drag.id) < i ? 'after' : 'before')) || undefined}>
              <span className="insp-ico insp-grip" aria-hidden="true" onPointerDown={grab(id)}>
                ⋮⋮
              </span>
              <span className={`insp-grow insp-whole${hidden.includes(id) ? ' insp-dim' : ''}`}>{name}</span>
              {([-1, 1] as const).map((by) => (
                <button key={by} type="button" className="insp-icon" data-arrow={by < 0 ? 'up' : 'down'} disabled={!items[i + by]} aria-label={t(by < 0 ? 'inspector.items.up' : 'inspector.items.down', { name })} onClick={(e) => step(id, i + by, e.currentTarget)}>
                  <Icon name="chevron-down" size={12} />
                </button>
              ))}
              <button type="button" className="insp-switch" role="switch" aria-checked={!hidden.includes(id)} aria-label={t('inspector.items.show', { name })} onClick={() => save(writeItems(stored, items, hidden.includes(id) ? hidden.filter((x) => x !== id) : [...hidden, id]))} />
            </li>
          );
        })}
      </ul>
      <p className="insp-note">{t('inspector.items.note')}</p>
    </div>
  );
}
