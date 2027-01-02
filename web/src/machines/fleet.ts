// The shared machine module: one machine list read from the
// core's `machine_status` snapshot, one order, the start-picker rows with their disabled reasons, and the Desktop signs
// (the decision card's `On <machine> · <path>` line, the chat header pill). Settings, the New tab picker, the decision
// card and the chat read it from here; later surfaces (Mobile S3, the Inspector, the sidebar tree) reuse it and draw
// no second copy.
import { useEffect, useSyncExternalStore } from 'react';
import { busyRetry, type CoreClient, type FolderNoteView, type HealthSnapshot, type LinkAccess, type MachinePolicyView } from '../api';
import type { Key } from '../i18n';
import { MACHINES_CHANGED_EVENT } from '../settings/shell/scope';
import { setFleetRefresh, setWatched } from './watch';
import { machineCall } from './wire';

type T = (key: Key, args?: Record<string, string | number>) => string;

/** One machine of the fleet. This Mac is `id: 'this-mac'` with no alias; every other machine is keyed by its alias. */
export interface FleetMachine {
  /** Display only. Never used to grant a start or resolve a working directory. */
  tree?: TreeProject[];
  id: string;
  alias: string | null;
  local: boolean;
  name: string;
  defaultName?: string | null;
  online: boolean;
  readOnly: boolean;
  access?: LinkAccess;
  updating: boolean;
  folders: Record<string, FolderNoteView>;
  /** `Config.projects`: Home path → path there. The one store that grants a start in a folder. */
  projects: Record<string, string>;
  roads?: PeerRoads;
  active: number;
  max?: number | null;
  health?: HealthSnapshot | null;
  policy?: MachinePolicyView | null;
  channel?: { state: string; since_ms?: number; latency_ms?: number; remote_version?: string } | null;
  error?: string | null;
}

export const THIS_MAC = 'this-mac';

export type TreeProject = {
  key: string;
  name: string;
  named: boolean;
  added: number | null;
  pinned: boolean;
  group?: readonly [string, number, number] | null;
};

/** Why the stages of another Mac are not the ones of now (machines/roads.rs). */
export type OldRoads = 'failed' | 'too_large' | 'unsupported';
type PeerCard = { id: string; title: string; state: string; not_now?: boolean; parent?: string; edges?: Record<string, { needs?: boolean; after?: boolean }> };
/** The key of a project: its path when this window knows it, else the one of `TreeProject`. */
export type PeerRoads = { old?: OldRoads; projects: Record<string, { old?: OldRoads; stages: { name: string; kind?: 'safety' | 'later' | null; cards: PeerCard[] }[] }> };

type StatusRow = {
  tree?: TreeProject[];
  roads?: PeerRoads;
  machine: string;
  display_name?: string | null;
  channel?: FleetMachine['channel'];
  error?: string | null;
  access?: LinkAccess;
  projects?: Record<string, string>;
  active_workers?: number;
  max_workers?: number | null;
  health?: HealthSnapshot | null;
  policy?: MachinePolicyView | null;
  folders?: Record<string, FolderNoteView>;
  updating_access?: boolean;
};
export type StatusReply = {
  machines: StatusRow[];
  local?: { label: string; display_name?: string | null; local_name?: string | null; role_note?: string | null; max_workers?: number | null; active_workers?: number } | null;
  health?: HealthSnapshot | null;
  fleet?: { runs_on?: 'this' | 'any' } | null;
};

export interface Fleet {
  machines: FleetMachine[];
  runsOn: 'this' | 'any';
  loaded: boolean;
}

/** The snapshot as the window reads it: This Mac first, then each machine the core lists. */
const LEVELS: readonly string[] = ['read-only', 'approval-required', 'auto-accept-edits', 'auto', 'full-access'];
/** A missing or unknown access value reads as `Manual`: it fails closed, as the core reads it. */
const knownAccess = (a: string | null | undefined): LinkAccess => (a && LEVELS.includes(a) ? (a as LinkAccess) : 'approval-required');

/** True when `host` is a `*.ts.net` MagicDNS name or a Tailscale IPv4 (`100.64.0.0/10`) / IPv6 (`fd7a:115c:a1e0::/48`) address. */
export function isTailscaleHost(host?: string | null): boolean {
  if (!host) return false;
  const raw = host.trim().replace(/\.+$/, '');
  const h = raw.startsWith('[') && raw.endsWith(']') ? raw.slice(1, -1) : raw;
  const lower = h.toLowerCase();
  if (lower.length > '.ts.net'.length && lower.endsWith('.ts.net')) return true;
  if (lower.startsWith('fd7a:115c:a1e0:')) return true;
  const m = lower.match(/^100\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (!m) return false;
  const [b, c, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  return b >= 64 && b <= 127 && c <= 255 && d <= 255;
}

/** True when a transport string indicates Tailscale (`tailscale` or `ssh+tailscale`). */
export function isTailscaleTransport(transport?: string | null): boolean {
  if (!transport) return false;
  const t = transport.trim().toLowerCase();
  return t === 'tailscale' || t === 'ssh+tailscale';
}

/** Classify whether a machine uses Tailscale. Checks `alias` ONLY when neither `host` nor `savedHost` is set. */
export function isTailscaleMachine(opts: {
  transport?: string | null;
  linkTransport?: string | null;
  host?: string | null;
  savedHost?: string | null;
  alias?: string | null;
}): boolean {
  if (isTailscaleTransport(opts.linkTransport) || isTailscaleTransport(opts.transport)) return true;
  const effectiveHost = opts.host?.trim() || opts.savedHost?.trim() || opts.alias?.trim();
  return isTailscaleHost(effectiveHost);
}

const cleanLocalHost = (s?: string | null) => {
  const trimmed = s?.trim();
  return trimmed && trimmed.toLowerCase() !== 'unknown' ? trimmed : null;
};

export function fleetFrom(r: StatusReply, thisMac = 'This Mac'): Fleet {
  const localDisplayName = r.local?.display_name?.trim() || null;
  const localDefaultName = cleanLocalHost(r.local?.local_name) || cleanLocalHost(r.health?.machine?.name) || thisMac;
  const local: FleetMachine = {
    id: THIS_MAC,
    alias: null,
    local: true,
    name: localDisplayName || localDefaultName,
    defaultName: localDefaultName,
    online: true,
    readOnly: false,
    updating: false,
    folders: {},
    projects: {},
    active: r.local?.active_workers ?? r.health?.capacity.active ?? 0,
    max: r.local?.max_workers ?? null,
    health: r.health ?? null,
    policy: r.local
      ? { display_name: localDisplayName, role_note: r.local.role_note ?? null, max_workers: r.local.max_workers ?? null }
      : null,
  };
  const others = r.machines.map((m): FleetMachine => {
    const displayName = m.policy?.display_name?.trim() || m.display_name?.trim() || null;
    const policy = m.policy ? { ...m.policy, display_name: displayName } : displayName ? { display_name: displayName } : null;
    return {
      id: m.machine,
      alias: m.machine,
      local: false,
      name: displayName || m.machine,
      online: m.channel?.state === 'up',
      readOnly: m.access === 'read-only',
      access: knownAccess(m.access),
      updating: !!m.updating_access,
      folders: m.folders ?? {},
      projects: m.projects ?? {},
      tree: m.tree,
      roads: m.roads,
      active: m.active_workers ?? m.health?.capacity.active ?? 0,
      max: m.policy?.max_workers ?? m.max_workers ?? null,
      health: m.health ?? null,
      policy,
      channel: m.channel ?? null,
      error: m.error ?? null,
    };
  });
  return { machines: machineOrder([local, ...others]), runsOn: r.fleet?.runs_on ?? 'this', loaded: true };
}

/** The one machine order: This Mac, online machines, `Read only` machines, offline machines; then by alias. */
export function machineOrder(list: FleetMachine[]): FleetMachine[] {
  const rank = (m: FleetMachine) => (m.local ? 0 : !m.online ? 3 : m.readOnly ? 2 : 1);
  return [...list].sort((a, b) => rank(a) - rank(b) || (a.alias ?? '').localeCompare(b.alias ?? ''));
}

/** At least one machine besides This Mac: the Desktop signs and the machine sections appear only then. */
export const multiMachine = (list: FleetMachine[]) => list.some((m) => !m.local);
/** A machine new work may start on: linked with more than `Read only`. */
export const writableLinks = (list: FleetMachine[]) => list.filter((m) => !m.local && !m.readOnly);

export const accessLabel = (t: T, access: LinkAccess | undefined): string =>
  access === 'read-only' ? t('machineUi.access.read-only') : t(`machinesAccess.level.${access ?? 'approval-required'}` as Key);

export type StartTarget = { value: string; label: string; disabled: boolean; reason?: string };
/** A start picker's rows, in the order given: This Mac as the Home marker, then each machine. A `Read only` machine is a
 *  disabled row with its reason (an absent row would give no reason); a machine that is not connected is disabled too. */
export function startTargets(list: FleetMachine[], t: T): StartTarget[] {
  // This Mac is always a target, also before the first status reply names it.
  const all = list.some((m) => m.local) ? list : [{ local: true } as FleetMachine, ...list];
  return all.map((m) => {
    if (m.local) return { value: '', label: t('machineUi.home'), disabled: false };
    const alias = m.alias!;
    if (m.readOnly) {
      const reason = t('machineUi.readOnlyReason');
      return { value: alias, label: t('machinesAccess.option', { alias, level: reason }), disabled: true, reason };
    }
    const level = accessLabel(t, m.access);
    if (!m.online) return { value: alias, label: t('machinesAccess.optionDown', { alias, level }), disabled: true };
    return { value: alias, label: t('machinesAccess.option', { alias, level }), disabled: false };
  });
}

type Where = { cwd: string; project: string; machine?: string };
/** The decision card's interim sign: where the command runs, once 2 or more machines are linked. */
export function decisionSign(s: Where, list: FleetMachine[], thisMac = 'This Mac'): { machine: string; path: string } | null {
  if (!multiMachine(list)) return null;
  return { machine: s.machine || thisMac, path: s.cwd || s.project };
}
/** The chat header pill: only for a session that is not on This Mac, and only once 2 or more machines are linked. */
export const chatPill = (s: { machine?: string }, list: FleetMachine[]): string | null => (s.machine && multiMachine(list) ? s.machine : null);

// The window's one copy of the snapshot, read by App on connect, on a machine change and every 30 s while in front.
let current: Fleet = { machines: [], runsOn: 'this', loaded: false };
const subs = new Set<() => void>();
export function setFleet(next: Fleet) {
  current = next;
  setWatched(next.machines.filter((m) => m.readOnly).map((m) => m.id));
  subs.forEach((f) => f());
}
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));
/** Each new snapshot, for a store that keeps something by machine. */
export const onFleet = (f: (fleet: Fleet) => void) => subscribe(() => f(current));
/** Whether the last snapshot still has this machine; true before the first one. */
export const isLinked = (id: string) => !current.loaded || current.machines.some((m) => m.id === id);
/** Whether nothing may be asked of that Mac: it does not answer, or it is not in the list of Macs, or that is not there yet. */
export const isAway = (f: Fleet, machine: string) => !f.machines.some((m) => m.id === machine && !m.local && m.online);
/** Where the portrait of the bot in this seat comes from, when that is another Mac: the row names it, never the bot here with that id. */
export const faceLink = (f: Fleet, s: { machine?: string; teammate?: string; bot_face?: string }) => (s.machine && s.teammate ? { machine: s.machine, away: isAway(f, s.machine), sha256: s.bot_face } : undefined);
/** For a request that waited: `isAway` in the snapshot of now. */
export const awayNow = (machine: string) => isAway(current, machine);
export const useFleet = () => useSyncExternalStore(subscribe, () => current);

export const readFleet = (core: CoreClient, thisMac?: string) => machineCall(core, 'machine_status').then((r) => fleetFrom(r as StatusReply, thisMac));

export function useFleetLoader(core: CoreClient, connected: boolean, thisMac: string) {
  useEffect(() => {
    if (!connected) return;
    let live = true;
    let latest = 0;
    const load = () => {
      const request = ++latest;
      return busyRetry(() => readFleet(core, thisMac)).then((f) => { if (live && request === latest) setFleet(f); }, () => {});
    };
    const read = () => void load();
    read();
    const unregister = setFleetRefresh(load);
    core.onPeerProjects = read;
    const every = setInterval(() => document.visibilityState === 'visible' && read(), 30_000);
    window.addEventListener(MACHINES_CHANGED_EVENT, read);
    return () => {
      live = false;
      unregister();
      core.onPeerProjects = () => {};
      clearInterval(every);
      window.removeEventListener(MACHINES_CHANGED_EVENT, read);
    };
  }, [core, connected, thisMac]);
}
