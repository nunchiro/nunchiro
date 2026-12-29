// Read-only project location popover opened from `⋯` on a project header (docs/design/tree-and-permissions.md).
// Reads ProjectPlaces/fleet state and writes nothing: zero edit controls. With 1 machine, shows calm local folder,
// worktree and session summary with no machine words; with 2+ machines, lists Runs on, Home, per-machine folders in
// shared machine order, expandable start picker rows with disabled reasons, and the link to Settings > Projects.
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { CoreClient } from '../api';
import { machineOrder, multiMachine, type Fleet, type FleetMachine } from '../machines/fleet';
import { StateDot, dotOf } from '../machines/MachinePill';
import { machineCall } from '../machines/wire';
import { openSetting } from '../settings/agents/open';
import type { Worktree } from '../tree';
import { agentState, LOCAL_KEYS, type Session } from '../types';
import { childTotal, childrenOnMachine, machineOf } from './marks';
import { plural, type T } from './state';

type Place = { runs_on?: string | null; default_machine?: string | null };

export interface ProjectLocationProps {
  project: string;
  name: string;
  branch?: string;
  seats: Session[];
  worktrees: Worktree[];
  fleet: Fleet;
  core?: CoreClient;
  t: T;
  onNew: (machine?: string) => void;
}

function folderPath(m: FleetMachine, project: string): string | null {
  if (m.local) return project;
  return m.projects[project] ?? null;
}

function placeKind(has: FleetMachine[], runsOn: string): 'local' | 'mixed' | 'remote' {
  if (runsOn !== 'this' && runsOn !== 'any' && runsOn !== 'default') return 'remote';
  if (has.length <= 1 && has.every((m) => m.local)) return 'local';
  return has.some((m) => m.local) ? 'mixed' : 'remote';
}

function activeCountOn(seats: Session[], machineKey: string, localNames: readonly string[]): number {
  const byId = new Map(seats.map((s) => [s.id, s]));
  const rootOf = (s: Session): Session => {
    let cur = s;
    for (let n = 0; cur.parent && n < 16; n++) {
      const p = byId.get(cur.parent);
      if (!p || p.id === cur.id) break;
      cur = p;
    }
    return cur;
  };
  let total = 0;
  for (const s of seats) {
    const root = rootOf(s);
    if (root === s) {
      if (agentState(s) === 'running' && machineOf(s) === machineKey) total += 1;
      const bm = childrenOnMachine(s, machineKey, localNames);
      if (bm !== undefined) total += bm;
    } else if (root.by_machine === undefined && agentState(s) === 'running' && machineOf(s) === machineKey) {
      total += 1;
    }
  }
  return total;
}

function StartPickerRows({ project, ordered, pinnedAlias, onPick, t }: { project: string; ordered: FleetMachine[]; pinnedAlias: string | null; onPick: (machine?: string) => void; t: T }) {
  const ready = ordered.filter((m) => !!folderPath(m, project) && m.online && !m.readOnly);
  const withFolder = ordered.filter((m) => !!folderPath(m, project));
  const noFolder = ordered.filter((m) => !folderPath(m, project));
  const foldMissing = ordered.length > 4;
  const shown = foldMissing ? withFolder : [...withFolder, ...noFolder];
  return (
    <div className="loc-picker" role="group" aria-label={t('treeView.loc.newSessionOn')}>
      {ready.length >= 2 && (
        <button type="button" className="tvitem loc-target" data-start-target="any" onClick={() => onPick(undefined)}>
          <span className="loc-tlabel">
            <span>{t('treeView.loc.anyReady')}</span>
            <span className="tvtag">{t('treeView.loc.balanced')}</span>
          </span>
        </button>
      )}
      {shown.map((m) => {
        const has = !!folderPath(m, project);
        const reason = m.readOnly
          ? t('treeView.loc.readOnlyReason')
          : !m.online
            ? t('treeView.offlineTag')
            : !has
              ? t('treeView.loc.noFolderOn', { machine: m.name })
              : null;
        const meter = !reason && m.max ? `${m.active} / ${m.max}` : !reason && m.active > 0 ? t('treeView.active', { n: m.active }) : !reason ? t('treeView.loc.ready') : reason;
        return (
          <button
            key={m.id}
            type="button"
            className="tvitem loc-target"
            data-start-target={m.local ? 'this-mac' : m.id}
            aria-disabled={reason ? 'true' : undefined}
            onClick={() => !reason && onPick(m.local ? undefined : m.alias ?? undefined)}
          >
            <span className="loc-glyph" aria-hidden>
              {m.local ? '★' : <StateDot state={dotOf(m)} />}
            </span>
            <span className="loc-tmain">
              <span className="loc-tlabel">
                <span>{m.name}</span>
                {m.local && <span className="loc-dim">{t('treeView.loc.homeTag')}</span>}
                {pinnedAlias !== null && pinnedAlias === m.alias && <span className="tvtag">{t('treeView.loc.pinned')}</span>}
              </span>
              <span className={`loc-tsub${reason ? ' warn' : ''}`}>{meter}</span>
            </span>
          </button>
        );
      })}
      {foldMissing && noFolder.length > 0 && <div className="loc-note">{plural(t, 'treeView.loc.moreNoFolder', noFolder.length)}</div>}
      <div className="loc-note">{t('treeView.loc.leadsHomeNote')}</div>
    </div>
  );
}

function LocationDialog({ anchor, onClose, project, name, branch, seats, worktrees, fleet, core, t, onNew }: ProjectLocationProps & { anchor: HTMLElement; onClose: (back: boolean) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: 0, top: 0 });
  const [place, setPlace] = useState<Place>({});
  const [pickerOpen, setPickerOpen] = useState(false);
  const multi = multiMachine(fleet.machines);

  useEffect(() => {
    if (!multi || !core) return;
    let live = true;
    void machineCall(core, 'task', { operation: 'list', project, all: true }).then(
      (r) => live && setPlace((r as { place?: Place }).place ?? {}),
      () => {},
    );
    return () => void (live = false);
  }, [core, multi, project]);

  useLayoutEffect(() => {
    const r = anchor.getBoundingClientRect();
    const w = box.current?.offsetWidth ?? 0;
    const h = box.current?.offsetHeight ?? 0;
    const below = r.bottom + 4;
    const top = below + h <= window.innerHeight - 8 ? below : Math.max(8, Math.min(r.top - h - 4, window.innerHeight - h - 8));
    setAt({ left: Math.max(8, Math.min(r.left, window.innerWidth - w - 8)), top });
  }, [anchor, pickerOpen]);

  useEffect(() => {
    box.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus();
  }, []);

  useEffect(() => {
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && !anchor.contains(e.target as Node) && onClose(false);
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), onClose(true));
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', esc, true);
    return () => (document.removeEventListener('pointerdown', away, true), document.removeEventListener('keydown', esc, true));
  }, [anchor, onClose]);

  const ordered = machineOrder(fleet.machines);
  const localMachine = ordered.find((m) => m.local);
  const localNames = [localMachine?.name ?? t('tree.thisMac'), ...LOCAL_KEYS];
  const activeSeats = seats.filter((s) => agentState(s) === 'running').length;
  const liveDescendants = seats.reduce((sum, s) => sum + (!s.parent ? childTotal(s.children) : 0), 0);

  const runsOn = place.runs_on === 'this' || place.runs_on === 'any' ? place.runs_on : place.default_machine || (fleet.runsOn === 'any' ? 'any' : 'this');
  const pinnedAlias = runsOn !== 'this' && runsOn !== 'any' && runsOn !== 'default' ? runsOn : null;
  const withFolder = ordered.filter((m) => !!folderPath(m, project));
  const noFolder = ordered.filter((m) => !folderPath(m, project));
  const kind = placeKind(withFolder, runsOn);
  const kindText = kind === 'local' ? t('treeView.loc.kindLocal') : kind === 'mixed' ? t('treeView.loc.kindMixed') : t('treeView.loc.kindRemote');
  const title = t('treeView.loc.title', { name });

  return createPortal(
    <div ref={box} className="hpop locpop glass" role="dialog" aria-label={title} data-loc-popover={project} style={{ left: at.left, top: at.top }}>
      <div className="loc-head">
        <span className="loc-title">{name}</span>
        {branch && <span className="loc-branch">{branch}</span>}
      </div>

      {multi ? (
        <>
          <div className="loc-kv">
            <span className="loc-k">{t('treeView.loc.runsOn')}</span>
            <span className="loc-v">
              {runsOn === 'any' ? (
                <>
                  {t('treeView.loc.anyReady')} <span className="tvtag">{t('treeView.loc.balanced')}</span>
                </>
              ) : pinnedAlias ? (
                <>
                  {ordered.find((m) => m.alias === pinnedAlias)?.name ?? pinnedAlias} <span className="tvtag">{t('treeView.loc.pinned')}</span>
                </>
              ) : (
                localMachine?.name ?? t('tree.thisMac')
              )}
            </span>
          </div>
          <div className="loc-kv">
            <span className="loc-k">{t('treeView.loc.homeRow')}</span>
            <span className="loc-v">
              {localMachine?.name ?? t('tree.thisMac')} <span className="loc-dim">· {kindText} · {plural(t, 'treeView.loc.machineCount', withFolder.length)}</span>
            </span>
          </div>
          <div className="loc-sep" />
          <div className="loc-rows">
            {withFolder.map((m) => {
              const path = folderPath(m, project)!;
              const n = activeCountOn(seats, m.local ? '' : m.id, localNames);
              const stateText = m.readOnly ? t('treeView.loc.readOnlyLink') : !m.online ? t('treeView.offlineTag') : n > 0 ? t('treeView.active', { n }) : t('treeView.loc.ready');
              return (
                <div key={m.id} className="loc-row" data-loc={m.id} data-state={m.readOnly ? 'read-only' : !m.online ? 'offline' : 'ready'}>
                  <span className={`loc-glyph${m.local ? ' star' : ''}`} aria-hidden>
                    {m.local ? '★' : <StateDot state={dotOf(m)} />}
                  </span>
                  <span className="loc-mname" title={m.name}>
                    {m.name}
                    {m.local && <span className="loc-dim"> {t('treeView.loc.homeTag')}</span>}
                  </span>
                  <span className="loc-path" title={path}>
                    <bdi>{path}</bdi>
                  </span>
                  <span className="loc-st">{stateText}</span>
                </div>
              );
            })}
            {ordered.length <= 4
              ? noFolder.map((m) => (
                  <div key={m.id} className="loc-row" data-loc={m.id} data-state="no-folder">
                    <span className="loc-glyph" aria-hidden>
                      <StateDot state={dotOf(m)} />
                    </span>
                    <span className="loc-mname" title={m.name}>{m.name}</span>
                    <span className="loc-path" />
                    <span className="loc-st warn">{t('treeView.loc.noFolder')}</span>
                  </div>
                ))
              : noFolder.length > 0 && (
                  <div className="loc-note" data-nofolder={noFolder.length}>
                    {plural(t, 'treeView.loc.moreNoFolder', noFolder.length)}
                  </div>
                )}
          </div>
          <div className="loc-sep" />
          <button type="button" className="tvitem loc-act" aria-expanded={pickerOpen} onClick={() => setPickerOpen((v) => !v)}>
            <span>{t('treeView.loc.newSessionOn')}</span>
            <span className="loc-arrow" aria-hidden>
              {pickerOpen ? '▾' : '▸'}
            </span>
          </button>
          {pickerOpen && (
            <StartPickerRows
              project={project}
              ordered={ordered}
              pinnedAlias={pinnedAlias}
              onPick={(machine) => (onClose(false), onNew(machine))}
              t={t}
            />
          )}
          <button type="button" className="tvitem loc-act" onClick={() => (onClose(false), openSetting('projects', ''))}>
            <span>{t('treeView.loc.manageFolders')}</span>
          </button>
        </>
      ) : (
        <>
          <div className="loc-kv">
            <span className="loc-k">{t('treeView.loc.folder')}</span>
            <span className="loc-path" title={project}>
              <bdi>{project}</bdi>
            </span>
          </div>
          {(worktrees.length > 0 || activeSeats > 0 || liveDescendants > 0) && (
            <div className="loc-meta">
              {worktrees.length > 0 && <span>{plural(t, 'treeView.loc.worktrees', worktrees.length)}</span>}
              {(activeSeats > 0 || liveDescendants > 0) && (
                <span>
                  {liveDescendants > 0 ? t('treeView.loc.sessionsSummary', { n: activeSeats, kids: liveDescendants }) : t('treeView.active', { n: activeSeats })}
                </span>
              )}
            </div>
          )}
          <div className="loc-sep" />
          <button type="button" className="tvitem loc-act" onClick={() => (onClose(false), onNew(undefined))}>
            <span>{t('treeView.loc.newSession')}</span>
          </button>
        </>
      )}
    </div>,
    document.body,
  );
}

/** Project header `⋯` button that opens the read-only location popover. */
export function ProjectLocationButton(props: ProjectLocationProps) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const back = useRef<HTMLElement | null>(null); // where the focus returns: the head's name when its menu pressed this button, which may be hidden
  const label = props.t('treeView.loc.button', { name: props.name });
  return (
    <>
      <button
        ref={btn}
        type="button"
        className="ptool ploc"
        data-loc-trigger={props.project}
        data-hint-skip
        aria-label={label}
        title={label}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={(e) => (e.stopPropagation(), (back.current = e.isTrusted ? btn.current : (btn.current?.closest('.head')?.querySelector<HTMLElement>('[data-menu]') ?? null)), setOpen((v) => !v))}
      >
        ⋯
      </button>
      {open && btn.current && <LocationDialog {...props} anchor={btn.current} onClose={(refocus) => (setOpen(false), refocus && back.current?.focus())} />}
    </>
  );
}
