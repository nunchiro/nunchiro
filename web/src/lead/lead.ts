// Ticket 990 (leader and room, docs/design/leader-room/index.html H2): the window's copy of the teammates (Settings > Team)
// and the few questions every leader view asks of it. A place is a project folder, or '' for Home (no project). Every new
// piece of the window keys on a `lead` teammate or on a Home teammate: with neither, nothing new is drawn.
import { useCallback, useEffect, useRef, useSyncExternalStore } from 'react';
import { busyRetry, type CoreClient } from '../api';
import type { ListedWorktree } from '../tree';
import { agentState, type Session } from '../types';
import type { Bot, FaceSidecar, TrackRecord } from '../bots/bots';

type Level = 'light' | 'standard' | 'deep';
/** Ticket 992: `level` absent is Auto (`level_max` its upper limit), else pinned; `next_level` is the level picked on the seat's
 *  row for the next task. A teammate with a `model` has no levels ("Custom model"). Ticket 994: `agent` names the ACP agent
 *  of a teammate whose `kind` is `acp`. */
export type Teammate = { id: string; name: string; job: string; kind: 'claude' | 'codex' | 'acp'; agent?: string | null; model?: string | null; effort?: string | null; project?: string | null; lead?: boolean; level?: Level | null; level_max?: Level | null; next_level?: Level | null };
export type BotReach = { private: boolean; web: unknown; hands: boolean };
/** `team_list`: the teammates and the folder every Home teammate works in (also Home's room). */
export type Team = { teammates: Teammate[]; bots?: Bot[]; records?: Record<string, TrackRecord>; faces?: Record<string, FaceSidecar>; reaches?: Record<string, BotReach>; home: string; coordinators?: Record<string, string>; gone?: Record<string, string> }; // the session each place's user named its coordinator // ticket 1168: `bots`, the same roster with face, seat and model rule

const NONE: Team = { teammates: [], home: '' };
let state: Team = NONE;
let client: CoreClient | null = null;
const subs = new Set<() => void>();
/** Settings > Team hands every list it gets here, so the tree and the headers follow a save at once. */
export function setTeam(next: Team) {
  state = next;
  subs.forEach((f) => f());
}
let asked = 0;
let shown = 0;
export const readTeam = (core: CoreClient) => core.request({ op: 'team_list' }) as Promise<Team>;
export async function refreshTeam(core: CoreClient | null = client) {
  if (!core) return;
  client = core;
  const n = ++asked;
  try {
    const got = await busyRetry(() => readTeam(core));
    if (n < shown) return; // the answer of a newer ask is in: this one can name an earlier Lead
    shown = n;
    setTeam(got);
  } catch {
    // A core without the team ops has no teammates: nothing new is drawn.
  }
}
export function useTeam(core: CoreClient, connected: boolean): Team {
  useEffect(() => void (connected && refreshTeam(core)), [core, connected]);
  return useSyncExternalStore(
    (f) => (subs.add(f), () => subs.delete(f)),
    () => state,
  );
}
/** Read the team when local sessions start or stop, or a snapshot shows a Lead change from another window or the CLI.
 *  App calls this once so the header and Inspector follow even while the tree is off screen. */
export function useTeamFollow(core: CoreClient, connected: boolean, sessions: Session[]) {
  const local = sessions.filter((s) => !s.machine);
  const running = local.filter((s) => s.state === 'running').map((s) => s.id).sort().join(',');
  const leads = local.filter((s) => s.project_lead).map((s) => `${s.id}:${s.project_lead}`).sort().join(',');
  useEffect(() => void (connected && refreshTeam(core)), [running, leads]); // eslint-disable-line react-hooks/exhaustive-deps -- a new link is `useTeam`'s
}

/** The team as the window has it now, for a piece that gets no client of its own (the chat's cards). */
export const useTeamNow = (): Team =>
  useSyncExternalStore(
    (f) => (subs.add(f), () => subs.delete(f)),
    () => state,
    () => NONE,
  );
/** onSchedules also fires on socket open. Only a new connection changes this snapshot. */
export const useCoreOpened = (core = client) =>
  useSyncExternalStore(useCallback((f: () => void) => core?.onSchedules(f) ?? (() => {}), [core]), () => core?.opened ?? 0);
/** One request on the window's core, for the same pieces. */
export async function askCore<R>(request: { op: string; [k: string]: unknown }) {
  if (!client) throw new Error('core disconnected');
  return (await client.request(request)) as R;
}
/** The projects the window knows a session of (Home's own folder is no project), for a list to pick one from. */
export const knownPlaces = (team: Team) => [...new Set([...team.teammates.map((m) => m.project ?? ''), ...known.filter((s) => !s.account_tab && !s.machine).map((s) => s.project)])].filter((p) => p && p !== team.home);

/** Ticket 990: the core finds the teammate's seat or starts it with its brief (`team_open`); the caller shows its tab. */
/** `anyway`: the owner's Start anyway, past a low-memory hold. */
function startSeat(core: CoreClient, id: string, options: { anyway?: boolean; fresh?: 'now' | 'handover' | 'close' }) {
  return core.request({ op: 'team_open', id, ...options }) as Promise<{ session: Session; started: boolean }>;
}

export async function openSeat(core: CoreClient, id: string, anyway = false) {
  // Refused for lack of a place, nothing has started; a seat that another press opened meanwhile is found, not started again.
  return busyRetry(() => startSeat(core, id, anyway ? { anyway } : {}));
}

/** App shows it in the status bar. A page or a dialog over the bar says it itself. */
let refused: (e: unknown) => void = () => {};
export const setSeatNote = (f: (e: unknown) => void) => void (refused = f);
export const seatNote = (e: unknown) => refused(e);
/** Opens the seat of the bot `id` in its tab, or says why it does not start. */
export const showSeat = (core: CoreClient, id: string, open: (id: string) => void) => void openSeat(core, id).then(({ session }) => open(session.id), seatNote);

/** Ticket 1096, ticket 1130 B-L3: a new conversation as a teammate's seat (never the old one resumed). `now` (owner 11-25,
 *  option A): one press; a running turn is stopped at once, a Lead between turns writes what is unfinished first and is
 *  closed once that turn ends. `close`: the owner closes a Lead whose handover ran out of time. `handover` is ticket 1096's
 *  own way (never mid-turn), still used for a Lead whose seat gets no one-press. Uses the window's core. */
export async function openFresh(id: string, how: 'now' | 'handover' | 'close') {
  if (!client) throw new Error('core disconnected');
  return startSeat(client, id, { fresh: how });
}
/** Ticket 1130 B-L3: Undo of a new conversation: session `old` is the teammate's seat again, in place of `seat`, the one
 *  the new conversation opened. That one is closed as any seat and stays in History (round 4: an Undo deletes nothing);
 *  when the teammate's seat is another session by now the core refuses and changes nothing. */
export async function undoFresh(id: string, old: string, seat: string) {
  if (!client) throw new Error('core disconnected');
  return (await client.request({ op: 'team_open', id, undo: old, seat })) as { session: Session; started: boolean };
}

/** Ticket 1130 B-L3: the conversations "New conversation" opened in this window; an empty one says what it keeps (ChatView). */
export const freshSeats = new Set<string>();

export const placeOfMate = (m: Teammate) => m.project ?? '';
/** A session's place: Home for the Home folder, else its project (a worktree session's project is its main checkout). */
export const placeOf = (s: Session, team: Team) => (team.home && s.project === team.home ? '' : s.project);
/** The folder a place's room is kept under. */
export const roomOfPlace = (place: string, team: Team) => place || team.home;
export const leadOf = (team: Team, place: string) => team.teammates.find((m) => m.lead && placeOfMate(m) === place) ?? null;
/** A configured Lead can be away. Use coordinatorOf when the running session is needed. */
export const hasLead = (team: Team, project: string) => !!team.coordinators?.[project] || !!leadOf(team, project === team.home ? '' : project);
const live = (s: Session) => agentState(s) === 'running' && !s.side_chat && !s.account_tab;
/** A teammate's seat in `project` while it runs: on this Mac, or on `machine`. Two Macs can have the same id for different bots. */
export const seatOf = (sessions: Session[], id: string, project: string, machine?: string) => sessions.find((s) => s.teammate === id && s.project === project && s.machine === machine && live(s)) ?? null;
/** The window's last snapshot (`useSeatFollow`), for an ask that comes with no session list (the palette's New Lead conversation). */
let known: Session[] = [];
export const liveSeat = (id: string, project: string) => seatOf(known, id, project);
/** Sixth look (Home S3): the word of a teammate with no running seat. One whose seat can be resumed (its run ended with
 *  the core) reads "resumable", as that seat's header, tab and status bar do; "not running" is one with no seat to continue. */
export const restKey = (sessions: Session[], id: string) => (sessions.some((s) => sitsHere(s, id) && s.state === 'resumable') ? 'mw.status.resumable' : 'lead.notRunning');
/** Sixth look (Home S3): an idle seat ended for a task at another level (team.rs `open_seat` starts the new seat and ends
 *  the old one in one lock) hands its open tab to the new seat, as the tree row does: the tab stayed on the closed seat,
 *  read only. Only a seat that was running at the last snapshot: a seat that ended earlier keeps its tab, so an old
 *  conversation can still be read beside the new one. */
export function useSeatFollow(sessions: Session[], tabs: string[], follow: (old: string, next: string) => void) {
  const before = useRef<Session[]>([]);
  useEffect(() => {
    for (const old of before.current) {
      if (!old.teammate || !live(old) || !tabs.includes(old.id)) continue;
      const next = seatOf(sessions, old.teammate, old.project, old.machine);
      if (next && next.id !== old.id && !sessions.some((s) => s.id === old.id && live(s))) follow(old.id, next.id);
    }
    before.current = known = sessions;
  }, [sessions]); // eslint-disable-line react-hooks/exhaustive-deps
}
/** Whether this session is a seat of the bot `id` of this Mac; a session of another Mac never is one (`seatOf`). */
export const sitsHere = (s: Session | null | undefined, id: string) => !!s && !s.machine && s.teammate === id;
export const botHere = (s: Session | null | undefined, team: Team) => team.bots?.find((b) => sitsHere(s, b.id));
export const mateHere = (s: Session | null | undefined, team: Team) => team.teammates.find((m) => sitsHere(s, m.id));
/** The teammate whose seat this session is, when that teammate leads its place. */
export const leadSeatMate = (s: Session | null, team: Team) => ((m) => (m?.lead ? m : null))(mateHere(s, team));

/** Rule 3 (H2): a project's independent worktrees (not owned by a lead's team). */
export const independent = (list: ListedWorktree[], project: string) => list.filter((w) => w.project === project && !w.team && !w.missing);

/** The lead a session works for, other than its own seat: its worktree is in the lead's team, its parent chain reaches
 *  the lead's seat, or it is another teammate of a place that has a lead. */
export function workingFor(s: Session, team: Team, sessions: Session[], list: ListedWorktree[]): Teammate | null {
  const lead = leadOf(team, placeOf(s, team));
  if (s.teammate && lead?.id === s.teammate) return null;
  const wt = list.find((w) => w.path === s.cwd && w.team);
  if (wt) return team.teammates.find((m) => m.id === wt.team) ?? null;
  if (!lead) return null;
  if (s.teammate) return lead;
  const byId = new Map(sessions.map((x) => [x.id, x]));
  let at: Session | undefined = s;
  for (let i = 0; i < 32 && at?.parent; i++) {
    at = byId.get(at.parent);
    if (sitsHere(at, lead.id)) return lead;
  }
  return null;
}
