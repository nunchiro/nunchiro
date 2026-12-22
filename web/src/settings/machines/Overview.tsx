// Settings > Machines, the top of the page: the calm 1-Mac card, the fleet default row, and the
// `Map | List` view of 2 or more machines. A click on a machine opens its detail panel below (MachineDetail.tsx).
import { useEffect, useId, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import type { LinkView } from '../../api';
import { accessLabel, isTailscaleHost, isTailscaleTransport, writableLinks, type FleetMachine } from '../../machines/fleet';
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

type Device = 'laptop' | 'desktop' | 'server';
/** A map card's icon: the owner's own name first (MacBook, Air, mini, Studio, iMac), then the form the machine
 *  reports, then its OS (a Mac with no other sign draws as a desktop, anything else as a server). */
export function deviceOf(m: FleetMachine): Device {
  const name = `${m.name} ${m.alias ?? ''}`.toLowerCase();
  // The desktop Macs go first: `Mac Pro` would otherwise match the laptop's `pro`.
  if (/\bmac[\s_-]*(mini|studio|pro)\b|imac/.test(name)) return 'desktop';
  if (/macbook|\bair\b|\bpro\b|laptop/.test(name)) return 'laptop';
  if (/\bmini\b|studio|imac|desktop/.test(name)) return 'desktop';
  const form = m.health?.machine.form;
  if (form === 'laptop' || form === 'desktop' || form === 'server') return form;
  return m.health?.machine.os === 'macos' ? 'desktop' : 'server';
}
const OS_NAMES: Record<string, string> = { macos: 'macOS', linux: 'Linux', windows: 'Windows' };
/** The card's quiet subtitle: the OS the machine reports (a proper noun, not translated); none while it is unknown. */
const osLine = (m: FleetMachine) => {
  const os = m.health?.machine.os;
  return os ? [OS_NAMES[os] ?? os, m.health?.machine.os_version].filter(Boolean).join(' ') : null;
};

/** 1 Mac: one calm card. No map, no balancing word, no access word. */
export function SoloCard({ t, m, open, onOpen }: { t: T; m: FleetMachine; open: boolean; onOpen: () => void }) {
  const room = m.health?.capacity.suggested;
  const free = diskFree(m);
  return (
    <>
      <button type="button" className={`mach-solo${open ? ' on' : ''}`} data-machine-card="this-mac" data-machine-node="this-mac" aria-expanded={open} onClick={(e) => (e.currentTarget.focus(), onOpen())}>
        <StrokeIcon name="server" />
        <span className="mach-solo-body">
          <span className="mach-solo-name">
            <span>{m.name}</span>
            {m.name !== t('machinesAccess.thisMac') && <span className="mach-chip mut" data-local-badge="">{t('machinesAccess.thisMac')}</span>}
          </span>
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
export function FleetRow({ t, value, localName, busy, onChange }: { t: T; value: 'this' | 'any'; localName?: string; busy: boolean; onChange: (v: 'this' | 'any') => void }) {
  const thisMac = t('machinesAccess.thisMac');
  const thisLabel = localName && localName !== thisMac ? `${localName} (${thisMac})` : thisMac;
  return (
    <div className="mach-fleet" data-setting="machines.runsOn">
      <label htmlFor="mach-runs-on">{t('machineUi.runsOn')}</label>
      <select id="mach-runs-on" className="sinp" value={value} disabled={busy} onChange={(e) => onChange(e.target.value as 'this' | 'any')}>
        <option value="this">{thisLabel}</option>
        <option value="any">{t('machineUi.anyReady')}</option>
      </select>
      <span className="mach-help">{t(value === 'any' ? 'machineUi.anyHelp' : 'machineUi.thisHelp')}</span>
    </div>
  );
}

const ZOOM_MIN = 0.5;
const ZOOM_MAX = 1.75;
const ZOOM_STEP = 0.25;
const PAN_LIMIT = 400;
const clampZoom = (z: number) => Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(z * 100) / 100));
const clampPan = (v: number) => Math.min(PAN_LIMIT, Math.max(-PAN_LIMIT, Math.round(v)));

export function matchesMachine(m: FleetMachine, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  const hay = `${m.name} ${m.defaultName ?? ''} ${m.local ? 'this mac' : ''} ${m.alias ?? ''} ${m.policy?.role_note ?? ''} ${(m.policy?.labels ?? []).join(' ')}`.toLowerCase();
  return hay.includes(needle);
}

export const linksOutCount = (links: LinkView[], peerCount: number) =>
  links.length ? links.filter((l) => l.editable !== false).length : peerCount;

const linksOutText = (t: T, n: number) =>
  n === 0 ? t('machineUi.linksOut.none') : n === 1 ? t('machineUi.linksOut.one') : t('machineUi.linksOut.many', { n });

const transportCue = (link?: LinkView, host?: string | null, detailTransport?: string | null) =>
  isTailscaleTransport(link?.transport) || isTailscaleTransport(detailTransport) || isTailscaleHost(host) ? 'Tailscale' : 'SSH';

/** The link line's state: the connection only, never the machine's work. A `connecting` or `reconnecting` channel is not
 *  `online` yet, so it is read before `online`. */
const connOf = (m: FleetMachine): 'connected' | 'reconnecting' | 'offline' =>
  m.updating || m.channel?.state === 'connecting' || m.channel?.state === 'reconnecting' ? 'reconnecting' : m.online ? 'connected' : 'offline';
const SLOW_MS = 250;

/** The capsule on the line: transport and latency while connected, else the state. It never prints `m.error`, which can
 *  hold an address or a path. */
function Transport({ t, m, cue }: { t: T; m: FleetMachine; cue: string }) {
  const conn = connOf(m);
  const ms = m.channel?.latency_ms;
  return (
    <span className="mach-edge-transport">
      {conn === 'offline' ? t('machineUi.state.offline') : conn === 'reconnecting' ? t(m.updating ? 'machineUi.edge.updating' : 'machineUi.edge.reconnecting') : (
        <>
          {cue}
          {ms != null && Number.isFinite(ms) && ms >= 0 && <> · <span className={`mach-edge-lat${ms >= SLOW_MS ? ' slow' : ''}`}>{Math.round(ms)}ms</span></>}
        </>
      )}
    </span>
  );
}

type EdgeGeom = { w: number; h: number; sx: number; sy: number; ex: number; ey: number; c1x: number; c2x: number };
const makeGeom = (w: number, h: number, sx: number, sy: number, ex: number, ey: number): EdgeGeom => {
  const dx = ex - sx;
  return { w, h, sx, sy, ex, ey, c1x: Math.round((sx + dx * 0.32) * 10) / 10, c2x: Math.round((sx + dx * 0.38) * 10) / 10 };
};

function relBox(el: HTMLElement, root: HTMLElement) {
  let x = 0;
  let y = 0;
  let cur: HTMLElement | null = el;
  while (cur && cur !== root) {
    x += cur.offsetLeft;
    y += cur.offsetTop;
    cur = cur.offsetParent as HTMLElement | null;
  }
  return { x, y, w: el.offsetWidth, h: el.offsetHeight };
}

function Node({ t, m, open, linksOut, match, onOpen, onQuickLink }: {
  t: T;
  m: FleetMachine;
  open: boolean;
  linksOut?: number;
  match?: 'true' | 'false' | 'origin';
  onOpen: () => void;
  onQuickLink?: () => void;
}) {
  const place = !m.readOnly && m.policy?.placement && m.policy.placement !== 'normal' ? t(`machines.placement.${m.policy.placement}`) : null;
  // A peer's line: Offline, Standby, or In use with its count. This Mac's line is its outgoing link count instead.
  // A peer still on its way back reads as its line does, never `Offline` beside `Reconnecting…`.
  const status = !m.online && connOf(m) === 'reconnecting'
    ? t(m.updating ? 'machineUi.edge.updating' : 'machineUi.edge.reconnecting')
    : !m.online || m.active <= 0 ? stateWord(t, m) : `${stateWord(t, m)} · ${countText(t, m)}`;
  const sub = osLine(m);
  // The label names the card and so replaces its text for a screen reader: the status and system lines are its description.
  const uid = useId();
  return (
    <div className={`mach-node-wrap${match === 'true' ? ' match' : ''}`}>
      <button
        type="button"
        className={`mach-node${open ? ' on' : ''}${m.online ? '' : ' off'}`}
        data-machine-node={m.id}
        data-match={match}
        aria-pressed={open}
        aria-label={t('machineUi.open', { name: m.name })}
        aria-describedby={sub ? `${uid}-meta ${uid}-sub` : `${uid}-meta`}
        onClick={(e) => (e.currentTarget.focus(), onOpen())}
      >
        <span className="mach-node-top">
          <span className="mach-node-ico"><StrokeIcon name={deviceOf(m)} /></span>
          <span className="mach-node-name">{m.name}</span>
        </span>
        <span className="mach-node-badges">
          {m.local && m.name !== t('machinesAccess.thisMac') && (
            <span className="mach-chip mut" data-local-badge="">{t('machinesAccess.thisMac')}</span>
          )}
          {/* Offline is already the status line; the chip stays for the other exceptions. */}
          {(m.online || m.updating) && <ExceptionChip t={t} m={m} />}
        </span>
        <span className="mach-node-meta" id={`${uid}-meta`}>
          <StateDot state={dotOf(m)} />
          {linksOut != null
            ? <span className="mach-node-links">{linksOutText(t, linksOut)}</span>
            : <span className="mach-num">{status}</span>}
          {place && <span className="mach-quiet">· {place}</span>}
        </span>
        {sub && <span className="mach-node-sub" id={`${uid}-sub`}>{sub}</span>}
      </button>
      {onQuickLink && (
        <button
          type="button"
          className="mach-node-add"
          data-quick-link={m.id}
          aria-label={t('machineUi.quickLink', { name: m.name })}
          title={t('machineUi.quickLink', { name: m.name })}
          onClick={onQuickLink}
        >
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false"><path d="M6 2v8M2 6h8" /></svg>
        </button>
      )}
    </div>
  );
}

/** Curved SVG bezier link from This Mac to a peer: connection health by stroke style, transport capsule + clickable access
 *  chip, hollow arrowhead and eye glyph for `Read only`, amber outline for `Full access`, and `Updating access` while in
 *  flight. */
function Edge({ t, m, link, incoming, host, transport, geom, onEdit, setRef }: {
  t: T;
  m: FleetMachine;
  link?: LinkView;
  incoming?: LinkView;
  host?: string | null;
  transport?: string | null;
  geom: EdgeGeom;
  onEdit: (from: HTMLElement) => void;
  setRef: (el: HTMLSpanElement | null) => void;
}) {
  const access = link?.access ?? m.access;
  const word = m.updating ? t('machineUi.updatingAccess') : accessLabel(t, access);
  const cue = transportCue(link, host, transport);
  const pathD = `M ${geom.sx} ${geom.sy} C ${geom.c1x} ${geom.sy}, ${geom.c2x} ${geom.ey}, ${geom.ex} ${geom.ey}`;
  const arrowD = `M ${geom.ex - 1} ${geom.ey - 4.5} L ${geom.ex + 7} ${geom.ey} L ${geom.ex - 1} ${geom.ey + 4.5} Z`;
  return (
    <span ref={setRef} className={`mach-edge ${connOf(m)}${m.error ? ' error' : ''}${access === 'read-only' ? ' read' : ''}${access === 'full-access' ? ' full' : ''}${m.updating ? ' upd' : ''}`} data-edge={m.id}>
      <svg className="mach-edge-svg" width={geom.w} height={geom.h} viewBox={`0 0 ${geom.w} ${geom.h}`} aria-hidden="true" focusable="false">
        <path className="mach-edge-path" d={pathD} />
        <path className={access === 'read-only' ? 'mach-edge-arrow hollow' : 'mach-edge-arrow'} d={arrowD} />
        {incoming && <path className={incoming.access === 'read-only' ? 'mach-edge-arrow hollow' : 'mach-edge-arrow'} transform={`translate(${geom.sx + 1} ${geom.sy})`} d="M8 -4.5 L0 0 L8 4.5 Z" />}
      </svg>
      <span className="mach-edge-mid">
        <Transport t={t} m={m} cue={cue} />
        <button type="button" className="mach-achip" aria-label={t('machineUi.edgeLabel', { from: t('machinesAccess.thisMac'), to: m.name, access: word })} onClick={(e) => onEdit(e.currentTarget)}>
          {!m.updating && <StrokeIcon name={access === 'read-only' ? 'eye' : 'usage'} size={12} />}
          {word}
        </button>
      </span>
    </span>
  );
}

/** 2-8 machines by default: interactive dot-grid canvas with zoom/pan, status legend, and curved SVG links. */
export function MachineMap({ t, list, links, hosts = {}, transports = {}, query = '', open, onOpen, onEdit, onQuickLink }: {
  t: T;
  list: FleetMachine[];
  links: LinkView[];
  hosts?: Record<string, string | null | undefined>;
  transports?: Record<string, string | null | undefined>;
  query?: string;
  open: string | null;
  onOpen: (id: string) => void;
  onEdit: (m: FleetMachine, from: HTMLElement) => void;
  onQuickLink: () => void;
}) {
  const home = list.find((m) => m.local)!;
  const peers = list.filter((m) => !m.local);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const [geoms, setGeoms] = useState<Record<string, EdgeGeom>>({});
  const mapRef = useRef<HTMLDivElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const homeRef = useRef<HTMLDivElement>(null);
  const edgeRefs = useRef<Record<string, HTMLSpanElement | null>>({});
  const dragRef = useRef<{ id: number; x: number; y: number; px: number; py: number } | null>(null);
  const userMovedRef = useRef(false);

  const measure = () => {
    const stage = stageRef.current;
    const homeEl = homeRef.current;
    if (!stage || !homeEl) return;
    const hb = relBox(homeEl, stage);
    const homeRight = hb.x + hb.w;
    const homeMidY = hb.y + hb.h / 2;
    const next: Record<string, EdgeGeom> = {};
    peers.forEach((m) => {
      const el = edgeRefs.current[m.id];
      if (!el) return;
      const eb = relBox(el, stage);
      const w = Math.max(120, eb.w);
      const h = Math.max(64, eb.h);
      const ex = w - 8;
      const ey = h / 2;
      next[m.id] = makeGeom(w, h, homeRight - eb.x, homeMidY - eb.y, ex, ey);
    });
    setGeoms(next);
  };

  const applyFit = () => {
    const mapEl = mapRef.current;
    const vp = viewportRef.current;
    const stage = stageRef.current;
    if (mapEl) {
      mapEl.scrollLeft = 0;
      mapEl.scrollTop = 0;
    }
    if (vp) {
      vp.scrollLeft = 0;
      vp.scrollTop = 0;
    }
    if (!vp || !stage) return;
    const cs = getComputedStyle(vp);
    const padX = (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0);
    const padY = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
    const availW = Math.max(1, vp.clientWidth - padX);
    const availH = Math.max(1, vp.clientHeight - padY);
    const contentW = Math.max(1, stage.scrollWidth);
    const contentH = Math.max(1, stage.scrollHeight);
    // Fit never shrinks: the map's smallest text is 11px at scale 1. A stage wider than the view starts at This Mac
    // and is dragged; only the owner's own zoom out goes below 1.
    const nextPan = {
      x: clampPan(Math.max(0, availW - contentW) / 2),
      y: clampPan(Math.max(0, availH - contentH) / 2),
    };
    setZoom(1);
    setPan((p) => (p.x === nextPan.x && p.y === nextPan.y ? p : nextPan));
  };

  const peerKey = peers.map((p) => `${p.id}:${p.online ? 1 : 0}:${p.policy?.role_note ?? ''}`).join('|');
  useLayoutEffect(() => {
    measure();
    if (!userMovedRef.current) applyFit();
    const stage = stageRef.current;
    const vp = viewportRef.current;
    if (!stage || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      measure();
      if (!userMovedRef.current) applyFit();
    });
    ro.observe(stage);
    if (vp) ro.observe(vp);
    return () => ro.disconnect();
  }, [peerKey]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const el = mapRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const delta = Math.max(-0.15, Math.min(0.15, -e.deltaY * 0.0025));
      if (delta === 0) return;
      userMovedRef.current = true;
      setZoom((z) => clampZoom(z + delta));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  const clearDrag = () => {
    if (!dragRef.current) return;
    dragRef.current = null;
    setDragging(false);
  };

  useEffect(() => {
    if (!dragging) return;
    window.addEventListener('blur', clearDrag);
    return () => window.removeEventListener('blur', clearDrag);
  }, [dragging]);

  const onPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button, a, input, select, .mach-map-bar, .mach-zoom, .mach-legend')) return;
    dragRef.current = { id: e.pointerId, x: e.clientX, y: e.clientY, px: pan.x, py: pan.y };
    try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* synthetic events may not hold capture */ }
    setDragging(true);
  };
  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d || d.id !== e.pointerId) return;
    if (!(e.buttons & 1)) {
      clearDrag();
      return;
    }
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (dx !== 0 || dy !== 0) userMovedRef.current = true;
    setPan({ x: clampPan(d.px + dx), y: clampPan(d.py + dy) });
  };
  const endDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragRef.current || dragRef.current.id !== e.pointerId) return;
    clearDrag();
  };

  const fit = () => {
    userMovedRef.current = false;
    applyFit();
  };

  const searching = query.trim().length > 0;
  const homeMatch = searching ? (matchesMachine(home, query) ? 'true' : 'origin') : undefined;
  const anyMatch = !searching || matchesMachine(home, query) || peers.some((p) => matchesMachine(p, query));
  const linkCount = linksOutCount(links, peers.length);

  return (
    <>
    <div
      ref={mapRef}
      className={`mach-map${peers.length > 8 ? ' compact' : ''}${dragging ? ' dragging' : ''}`}
      data-zoom={String(Math.round(zoom * 100))}
      style={{ backgroundPosition: `${pan.x}px ${pan.y}px` }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onLostPointerCapture={endDrag}
    >
      <div ref={viewportRef} className="mach-viewport">
        <div ref={stageRef} className="mach-stage" style={{ transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})` }}>
          <div ref={homeRef} className="mach-map-home">
            <Node t={t} m={home} open={open === home.id} linksOut={linkCount} match={homeMatch} onOpen={() => onOpen(home.id)} onQuickLink={onQuickLink} />
          </div>
          <div className="mach-map-peers">
            {peers.map((m, i) => {
              const matched = !searching || matchesMachine(m, query);
              const geom = geoms[m.id] ?? makeGeom(156, 108, 0, 54 + ((peers.length - 1) / 2 - i) * 116, 148, 54);
              return (
                <div className={`mach-lane${searching && !matched ? ' dimmed' : ''}`} key={m.id}>
                  <Edge
                    t={t}
                    m={m}
                    incoming={links.find((l) => l.editable === false && l.alias === m.alias)}
                    link={links.find((l) => l.alias === m.alias && l.editable !== false)}
                    host={m.alias ? hosts[m.alias] : undefined}
                    transport={m.alias ? transports[m.alias] : undefined}
                    geom={geom}
                    onEdit={(from) => onEdit(m, from)}
                    setRef={(el) => { edgeRefs.current[m.id] = el; }}
                  />
                  <Node
                    t={t}
                    m={m}
                    open={open === m.id}
                    match={searching ? (matched ? 'true' : 'false') : undefined}
                    onOpen={() => onOpen(m.id)}
                  />
                </div>
              );
            })}
          </div>
        </div>
        {!anyMatch && <p className="mach-map-empty" role="status">{t('machineUi.noMatch')}</p>}
      </div>
      <div className="mach-map-bar">
        <div className="mach-legend" role="list" aria-label={t('machineUi.legend')}>
          <span className="mach-leg-item" role="listitem">
            <svg className="mach-leg-sw mach-leg-sw-connected" width="18" height="8" viewBox="0 0 18 8" aria-hidden="true" focusable="false"><path d="M1 4h16" /></svg>
            {t('machineUi.legend.connected')}
          </span>
          <span className="mach-leg-item" role="listitem">
            <svg className="mach-leg-sw mach-leg-sw-reconnecting" width="18" height="8" viewBox="0 0 18 8" aria-hidden="true" focusable="false"><path d="M1 4h16" /></svg>
            {t('machineUi.legend.reconnecting')}
          </span>
          <span className="mach-leg-item" role="listitem">
            <svg className="mach-leg-sw mach-leg-sw-offline" width="18" height="8" viewBox="0 0 18 8" aria-hidden="true" focusable="false"><path d="M1 4h16" /></svg>
            {t('machineUi.state.offline')}
          </span>
          <span className="mach-leg-item" role="listitem">
            <svg className="mach-leg-sw mach-leg-sw-link" width="20" height="10" viewBox="0 0 20 10" aria-hidden="true" focusable="false">
              <path d="M1 5h12" />
              <path className="mach-leg-arrow" d="M11 2l6 3-6 3z" />
            </svg>
            {t('machineUi.legend.link')}
          </span>
        </div>
        <div className="mach-zoom" role="group" aria-label={t('machineUi.mapZoom')}>
          <button type="button" aria-label={t('machineUi.zoomOut')} disabled={zoom <= ZOOM_MIN} onClick={() => { userMovedRef.current = true; setZoom((z) => clampZoom(z - ZOOM_STEP)); }}>−</button>
          <button type="button" aria-label={t('machineUi.zoomIn')} disabled={zoom >= ZOOM_MAX} onClick={() => { userMovedRef.current = true; setZoom((z) => clampZoom(z + ZOOM_STEP)); }}>+</button>
          <button type="button" aria-label={t('machineUi.zoomFit')} title={t('machineUi.zoomFitHint')} onClick={fit}><StrokeIcon name="fit" size={14} /></button>
        </div>
      </div>
    </div>
    <p className="mach-map-sum">{t(linkCount === 1 ? 'machineUi.mapSum.one' : 'machineUi.mapSum.many', { n: list.length, m: linkCount })}</p>
    </>
  );
}

const FILTERS = ['all', 'ready', 'attention', 'offline', 'read'] as const;
type Filter = (typeof FILTERS)[number];
/** 9 or more machines by default: one row per machine with the inline `Use for new work` select, the filter and the
 *  fleet footer (a `Read only` machine is never counted as room for work). */
export function MachineList({ t, list, big, query = '', open, onOpen, onPlace }: { t: T; list: FleetMachine[]; big: boolean; query?: string; open: string | null; onOpen: (id: string) => void; onPlace: (m: FleetMachine, p: Placement) => void }) {
  const [filter, setFilter] = useState<Filter>('all');
  const matches = (m: FleetMachine, f: Filter) => (f === 'all' ? true : f === 'read' ? m.readOnly : statusOf(m) === f);
  const rank = (m: FleetMachine) => (statusOf(m) === 'attention' ? 0 : m.local ? 1 : 2);
  const rows = list.filter((m) => matches(m, filter) && matchesMachine(m, query)).sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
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
        </div>
      )}
      <div className="mach-list" role="table" aria-label={t('page.machines')}>
        <div className="mach-lr mach-lh" role="row">
          {(['machine', 'workers', 'health', 'use', 'access'] as const).map((c) => <span key={c} role="columnheader">{t(`machineUi.col.${c}`)}</span>)}
        </div>
        {rows.length === 0 && <p className="mach-note">{t('machineUi.noMatch')}</p>}
        {rows.map((m) => (
          <div key={m.id} role="row" tabIndex={0} className={`mach-lr${open === m.id ? ' on' : ''}`} data-machine-item={m.id} aria-label={t('machineUi.open', { name: m.name })} onClick={(e) => !(e.target as HTMLElement).closest('select,button') && onOpen(m.id)} onKeyDown={(e) => e.key === 'Enter' && e.target === e.currentTarget && onOpen(m.id)}>
            <span role="cell" className="mach-l-name"><button type="button" className="mach-l-btn" aria-label={t('machineUi.open', { name: m.name })} onClick={() => onOpen(m.id)}><StateDot state={dotOf(m)} /><b>{m.name}</b>{m.local ? (m.name !== t('machinesAccess.thisMac') && <span className="mach-chip mut" data-local-badge="">{t('machinesAccess.thisMac')}</span>) : <span className="mach-quiet mono">{m.alias}</span>}</button></span>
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
