// The line "No session · N" and its groups (docs/design/tree-and-permissions.md): closed at the start, open in place.
import { useState, type ReactNode } from 'react';
import type { Key } from '../i18n';
import { Icon } from '../icons/Icon';
import { StrokeIcon } from '../settings/shell/NavIcon';
import type { Place } from './noSession';
import { StatusMark } from './RowIcon';
import type { T } from './state';

const GROUPS: Record<Place, { title: Key; name: string; icon: ReactNode }> = {
  finished: { title: 'noSession.finished', name: 'done', icon: <StatusMark state="done" /> },
  dirty: { title: 'noSession.dirty', name: 'commit', icon: <StrokeIcon name="commit" size={14} /> },
  unmerged: { title: 'noSession.unmerged', name: 'branch', icon: <Icon name="git-branch" size={14} /> },
  same: { title: 'noSession.same', name: 'idle', icon: <StatusMark state="idle" /> },
};
const SHOWN = 3;

export function NoSession({ line, row, onCleanUp, t }: { line: ReadonlyMap<string, Place>; row: (path: string, icon: ReactNode, title: string) => ReactNode; onCleanUp: () => void; t: T }) {
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const flip = (key: string) => setOpen((o) => (o.has(key) ? new Set([...o].filter((k) => k !== key)) : new Set([...o, key])));
  const arrow = (key: string) => <span className="r"><Icon name={open.has(key) ? 'chevron-down' : 'chevron-right'} size={12} /></span>;
  return (
    <>
      <button type="button" className="row fin" aria-expanded={open.has('line')} onClick={() => flip('line')}>
        <Icon name="file-directory" size={14} />
        <span>{t('noSession.line', { n: line.size })}</span>
        {arrow('line')}
      </button>
      {open.has('line') &&
        (Object.keys(GROUPS) as Place[]).map((place) => {
          const [paths, title] = [[...line].filter(([, p]) => p === place).map(([path]) => path), t(GROUPS[place].title)];
          const icon = <span data-place-icon={GROUPS[place].name}>{GROUPS[place].icon}</span>;
          return paths.length > 0 && (
            <div key={place} className="nosg">
              <button type="button" className="row fin nosh" aria-expanded={open.has(place)} aria-label={`${title} · ${paths.length}`} onClick={() => flip(place)}>
                {icon}
                <span>{title}</span>
                <span className="dim">{paths.length}</span>
                {arrow(place)}
              </button>
              {place === 'finished' && <button type="button" className="btn" aria-haspopup="dialog" onClick={(e) => (e.currentTarget.focus(), onCleanUp())}>{t('noSession.cleanUp')}</button>}
              {open.has(place) && (
                <div className="nosk">
                  {paths.slice(0, open.has(`all ${place}`) ? undefined : SHOWN).map((path) => row(path, icon, title))}
                  {paths.length > SHOWN && <button type="button" className="more" aria-expanded={open.has(`all ${place}`)} onClick={() => flip(`all ${place}`)}>{open.has(`all ${place}`) ? t('tree.showFewer') : t('noSession.all', { n: paths.length })}</button>}
                </div>
              )}
            </div>
          );
        })}
    </>
  );
}
