// Settings > Machines, the top of the page: the calm 1-Mac card, the fleet default row, and the
// `Map | List` view of 2 or more machines. A click on a machine opens its detail panel below (MachineDetail.tsx).
import { useState } from 'react';
import type { LinkView } from '../../api';
import { accessLabel, writableLinks, type FleetMachine } from '../../machines/fleet';
import { dotOf, StateDot } from '../../machines/MachinePill';
import { StrokeIcon } from '../shell/NavIcon';
import type { T } from './MachineRow';

export const PLACEMENTS = ['prefer', 'normal', 'avoid', 'off'] as const;
export type Placement = (typeof PLACEMENTS)[number];
const fmtGB = (g?: number | null) => (g == null ? null : g >= 1000 ? `${(g / 1000).toFixed(1)} TB` : `${g} GB`);
export const stateDisk = (m: FleetMachine) => m.health?.health.disk.find((d) => d.role === 'state') ?? m.health?.health.disk[0];
export const diskFree = (m: FleetMachine) => fmtGB(stateDisk(m)?.free_gb);
export const memTight = (m: FleetMachine) => !!m.health && m.health.health.memory.level !== 'normal' && m.health.health.memory.level !== 'unknown';
export const diskLow = (m: FleetMachine) => !!stateDisk(m) && stateDisk(m)!.level !== 'normal' && stateDisk(m)!.level !== 'unknown';
/** The meter's scale: the owner's cap, else the snapshot's suggestion. */
export const scaleOf = (m: FleetMachine) => m.max ?? m.health?.capacity.owner_max ?? m.health?.capacity.suggested ?? 0;
export const countText = (t: T, m: FleetMachine) => (m.max ? t('machineUi.countOf', { n: m.active, max: m.max }) : String(m.active));
export const stateWord = (t: T, m: FleetMachine) => t(!m.online ? 'machineUi.state.offline' : m.active > 0 ? 'machineUi.state.inUse' : 'machineUi.state.standby');
type Status = 'ready' | 'attention' | 'offline';
export const statusOf = (m: FleetMachine): Status => (!m.online ? 'offline' : memTight(m) || diskLow(m) ? 'attention' : 'ready');

/** At most one exception chip, by priority: Updating > Offline > Read only > Memory tight > Disk low. */
function ExceptionChip({ t, m }: { t: T; m: FleetMachine }) {
  if (m.updating) return <span className="mach-chip acc">{t('machineUi.updating')}</span>;
  if (!m.online && !m.local) return <span className="mach-chip bad">{t('machineUi.state.offline')}</span>;
  if (m.readOnly) return <span className="mach-chip mut"><StrokeIcon name="eye" size={12} />{t('machineUi.access.read-only')}</span>;
  if (memTight(m)) return <span className="mach-chip warn">{t('machineUi.memory.tight')}</span>;
  if (diskLow(m)) return <span className="mach-chip warn">{t('machineUi.diskLow')}</span>;
  return null;
}
function Meter({ m }: { m: FleetMachine }) {
  const scale = scaleOf(m);
  const filled = !m.online || m.active <= 0 || !scale ? 0 : Math.min(10, Math.max(1, Math.round((m.active / scale) * 10)));
  return <span className="mach-cells" aria-hidden="true">{Array.from({ length: 10 }, (_, i) => <i key={i} className={i < filled ? 'on' : ''} />)}</span>;
}
const battery = (m: FleetMachine) => (m.health?.health.power?.source === 'battery' && m.health.health.power.pct != null ? m.health.health.power.pct : null);

/** 1 Mac: one calm card. No map, no balancing word, no access word. */
export function SoloCard({ t, m, open, onOpen }: { t: T; m: FleetMachine; open: boolean; onOpen: () => void }) {
  const room = m.health?.capacity.suggested;
  const free = diskFree(m);
  return (
    <>
      <button type="button" className={`mach-solo${open ? ' on' : ''}`} data-machine-card="this-mac" data-machine-node="this-mac" aria-expanded={open} onClick={(e) => (e.currentTarget.focus(), onOpen())}>
        <StrokeIcon name="server" />
        <span className="mach-solo-body">
          <span className="mach-solo-name">{t('machinesAccess.thisMac')}</span>
          <span className="mach-solo-line">{room != null ? t('machineUi.soloLine', { n: m.active, room }) : t('machineUi.workers', { n: m.active })}</span>
          <span className="mach-solo-line">{[t(memTight(m) ? 'machineUi.memory.tight' : 'machineUi.memory.normal'), free && t('machineUi.free', { size: free })].filter(Boolean).join(' · ')}</span>
        </span>
        <span className="mach-solo-state"><StateDot state={dotOf(m)} />{stateWord(t, m)}</span>
      </button>
      <p className="mach-note">{t('machineUi.soloNote')}</p>
    </>
  );
}

/** `New work runs on [ This Mac | Any ready machine ]`: the one fleet default, shown when a writable link exists. */
export function FleetRow({ t, value, busy, onChange }: { t: T; value: 'this' | 'any'; busy: boolean; onChange: (v: 'this' | 'any') => void }) {
  return (
    <div className="mach-fleet" data-setting="machines.runsOn">
      <label htmlFor="mach-runs-on">{t('machineUi.runsOn')}</label>
      <select id="mach-runs-on" className="sinp" value={value} disabled={busy} onChange={(e) => onChange(e.target.value as 'this' | 'any')}>
        <option value="this">{t('machinesAccess.thisMac')}</option>
        <option value="any">{t('machineUi.anyReady')}</option>
      </select>
      <span className="mach-help">{t(value === 'any' ? 'machineUi.anyHelp' : 'machineUi.thisHelp')}</span>
    </div>
  );
}

function Node({ t, m, open, onOpen }: { t: T; m: FleetMachine; open: boolean; onOpen: () => void }) {
  const pct = battery(m);
  return (
    <button type="button" className={`mach-node${open ? ' on' : ''}${m.online ? '' : ' off'}`} data-machine-node={m.id} aria-pressed={open} aria-label={t('machineUi.open', { name: m.name })} onClick={(e) => (e.currentTarget.focus(), onOpen())}>
      <span className="mach-node-top">
        <StrokeIcon name="server" />
        <span className="mach-node-name">{m.name}</span>
        <ExceptionChip t={t} m={m} />
      </span>
      <span className={`mach-node-sub${m.local ? '' : ' mono'}`}>{m.local ? t('machinesAccess.thisMac') : m.alias}</span>
      <span className="mach-node-meter">
        {!m.readOnly && <Meter m={m} />}
        <span className="mach-num">{m.online ? countText(t, m) : '—'}</span>
        {!m.readOnly && m.policy?.placement && m.policy.placement !== 'normal' && <span className="mach-quiet">{t(`machines.placement.${m.policy.placement}`)}</span>}
        {pct != null && <span className="mach-quiet">{t('machineUi.battery', { pct })}</span>}
      </span>
    </button>
  );
}

/** The arrow from This Mac to a machine: liveness by line style, the access word always as text, a hollow head and an eye
 *  for `Read only`, an amber outline for `Full access`, and `Updating access` while a change is in flight. */
function Edge({ t, m, link, onEdit }: { t: T; m: FleetMachine; link?: LinkView; onEdit: () => void }) {
  const access = link?.access ?? m.access;
  const live = !m.online ? 'offline' : m.active > 0 ? 'inuse' : 'standby';
  const word = m.updating ? t('machineUi.updatingAccess') : accessLabel(t, access);
  return (
    <span className={`mach-edge ${live}${access === 'read-only' ? ' read' : ''}${access === 'full-access' ? ' full' : ''}${m.updating ? ' upd' : ''}`} data-edge={m.id}>
      <span className="mach-edge-line" aria-hidden="true" />
      <button type="button" className="mach-achip" aria-label={t('machineUi.edgeLabel', { from: t('machinesAccess.thisMac'), to: m.name, access: word })} onClick={onEdit}>
        {access === 'read-only' && !m.updating && <StrokeIcon name="eye" size={12} />}
        {word}
      </button>
      <span className="mach-edge-head" aria-hidden="true" />
    </span>
  );
}

/** 2-8 machines by default: a fixed computed layout, never saved. This Mac on the left, the others in columns of up to 4. */
export function MachineMap({ t, list, links, open, onOpen, onEdit }: { t: T; list: FleetMachine[]; links: LinkView[]; open: string | null; onOpen: (id: string) => void; onEdit: (m: FleetMachine) => void }) {
  const home = list.find((m) => m.local)!;
  const peers = list.filter((m) => !m.local);
  const rows = Math.min(4, peers.length);
  return (
    <div className={`mach-map${peers.length > 8 ? ' compact' : ''}`}>
      <div className="mach-map-home"><Node t={t} m={home} open={open === home.id} onOpen={() => onOpen(home.id)} /></div>
      <div className="mach-map-peers" style={{ gridTemplateRows: `repeat(${rows}, auto)` }}>
        {peers.map((m) => (
          <div className="mach-lane" key={m.id}>
            <Edge t={t} m={m} link={links.find((l) => l.to === m.alias && l.editable !== false)} onEdit={() => onEdit(m)} />
            <Node t={t} m={m} open={open === m.id} onOpen={() => onOpen(m.id)} />
          </div>
        ))}
      </div>
    </div>
  );
}

const FILTERS = ['all', 'ready', 'attention', 'offline', 'read'] as const;
type Filter = (typeof FILTERS)[number];
/** 9 or more machines by default: one row per machine with the inline `Use for new work` select, the filter and the
 *  fleet footer (a `Read only` machine is never counted as room for work). */
export function MachineList({ t, list, big, open, onOpen, onPlace }: { t: T; list: FleetMachine[]; big: boolean; open: string | null; onOpen: (id: string) => void; onPlace: (m: FleetMachine, p: Placement) => void }) {
  const [filter, setFilter] = useState<Filter>('all');
  const [q, setQ] = useState('');
  const matches = (m: FleetMachine, f: Filter) => (f === 'all' ? true : f === 'read' ? m.readOnly : statusOf(m) === f);
  const rank = (m: FleetMachine) => (statusOf(m) === 'attention' ? 0 : m.local ? 1 : 2);
  const rows = list.filter((m) => matches(m, filter) && (!q || `${m.name} ${m.alias ?? ''} ${(m.policy?.labels ?? []).join(' ')}`.toLowerCase().includes(q.toLowerCase()))).sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
  const writable = list.filter((m) => !m.readOnly);
  const workers = writable.reduce((s, m) => s + (m.online ? m.active : 0), 0);
  const ro = list.length - writable.length;
  return (
    <>
      {big && (
        <div className="mach-filters">
          <div className="mach-fchips" role="group" aria-label={t('machineUi.filter')}>
            {FILTERS.map((f) => <button key={f} type="button" className="mach-fchip" aria-pressed={filter === f} onClick={() => setFilter(f)}>{t(`machineUi.filter.${f}`)} <b>{list.filter((m) => matches(m, f)).length}</b></button>)}
          </div>
          <input className="sinp" type="search" aria-label={t('machineUi.search')} placeholder={t('machineUi.search')} value={q} onChange={(e) => setQ(e.target.value)} />
        </div>
      )}
      <div className="mach-list" role="table" aria-label={t('page.machines')}>
        <div className="mach-lr mach-lh" role="row">
          {(['machine', 'workers', 'health', 'use', 'access'] as const).map((c) => <span key={c} role="columnheader">{t(`machineUi.col.${c}`)}</span>)}
        </div>
        {rows.length === 0 && <p className="mach-note">{t('machineUi.noMatch')}</p>}
        {rows.map((m) => (
          <div key={m.id} role="row" tabIndex={0} className={`mach-lr${open === m.id ? ' on' : ''}`} data-machine-item={m.id} aria-label={t('machineUi.open', { name: m.name })} onClick={(e) => !(e.target as HTMLElement).closest('select,button') && onOpen(m.id)} onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && onOpen(m.id)}>
            <span role="cell" className="mach-l-name"><button type="button" className="mach-l-btn" aria-label={t('machineUi.open', { name: m.name })} onClick={() => onOpen(m.id)}><StateDot state={dotOf(m)} /><b>{m.name}</b><span className={m.local ? 'mach-quiet' : 'mach-quiet mono'}>{m.local ? t('machinesAccess.thisMac') : m.alias}</span></button></span>
            <span role="cell">{!m.online ? '—' : <>{!m.readOnly && <Meter m={m} />}<span className="mach-num">{m.readOnly ? m.active : countText(t, m)}</span></>}</span>
            <span role="cell"><ExceptionChip t={t} m={m} /></span>
            <span role="cell">{m.readOnly ? '—' : (
              <select className="sinp" aria-label={t('machineUi.useFor', { name: m.name })} value={m.policy?.placement ?? 'normal'} onChange={(e) => onPlace(m, e.target.value as Placement)}>
                {PLACEMENTS.map((p) => <option key={p} value={p}>{t(`machines.placement.${p}`)}</option>)}
              </select>
            )}</span>
            <span role="cell">{m.local ? '—' : m.updating ? t('machineUi.updatingAccess') : accessLabel(t, m.access)}</span>
          </div>
        ))}
      </div>
      <p className="mach-foot">
        <b>{t('machineUi.fleetNow', { n: workers, m: writable.length })}</b>
        {ro > 0 && ` ${t('machineUi.fleetRo', { n: ro })}`}
      </p>
    </>
  );
}

export const anyWritable = (list: FleetMachine[]) => writableLinks(list).length > 0;
