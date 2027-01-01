// A presentation of the existing reporting chains. Nothing here changes who receives a result.
import { coordinates } from '../lead/coordinator';
import { leadSeatMate, type Team } from '../lead/lead';
import { agentState, asks, withResumed, type Session } from '../types';
import { childOwners, childTotal, liveKid } from './marks';

export function leadRows(sessions: Session[], team: Team, staffed: ReadonlySet<string>) {
  const place = (s: Session) => JSON.stringify([s.machine ?? '', s.project]);
  const current = new Map<string, Session>();
  const previous = new Map<string, Session[]>();
  const hidden = new Map<string, string>();
  const roots = new Set<string>();
  const running = sessions.filter((s) => !s.side_chat && agentState(s) === 'running');
  // The core still marks a resumable bot seat as current. A running replacement wins.
  for (const s of sessions) {
    if (!s.side_chat && s.state === 'resumable' && s.teammate && s.project_lead === 'current') current.set(place(s), s);
  }
  for (const s of running) {
    if (s.project_lead === 'current' || (!s.machine && !s.project_lead && coordinates(team, sessions, s))) {
      current.set(place(s), s);
    }
  }
  for (const lead of current.values()) roots.add(lead.id);
  for (const s of sessions) {
    if (s.side_chat || s.state === 'closed' || !(s.project_lead === 'former' || leadSeatMate(s, team))) continue;
    const lead = current.get(place(s));
    if (!lead || lead.id === s.id) continue;
    roots.add(s.id);
    hidden.set(s.id, lead.id);
    const group = previous.get(lead.id) ?? [];
    group.push(s);
    previous.set(lead.id, group);
  }

  // A promoted worker is a root here even when the original parent link is still present.
  const owners = childOwners(sessions, staffed, (s) => {
    const lead = current.get(place(s));
    if (lead?.state === 'resumable') return lead.id;
    return running.find((x) => !s.machine && x.project === s.project && !!leadSeatMate(x, team))?.id;
  }, roots);
  const children = new Map<string, Session[]>();
  // Core totals still include a worker promoted to Lead and all of that worker's descendants.
  // Deduct that subtree from its old parent before adding the two groups together.
  const promoted = new Map<string, Session[]>();
  const byId = withResumed(new Map(sessions.map((s) => [s.id, s])), sessions);
  for (const s of sessions) {
    if (roots.has(s.id) && s.parent) {
      const parent = byId.get(s.parent);
      if (parent && parent.state !== 'closed') {
        const root = owners.get(parent.id) ?? parent.id;
        promoted.set(root, [...(promoted.get(root) ?? []), s]);
      }
    }
    const parent = owners.get(s.id);
    if (!parent || !liveKid(s)) continue;
    const list = children.get(parent) ?? [];
    list.push(s);
    children.set(parent, list);
  }
  const isCurrent = (s: Session) => current.get(place(s))?.id === s.id;
  const rowFor = (id: string) => {
    const owner = owners.get(id) ?? id;
    return hidden.get(owner) ?? owner;
  };
  const group = (lead: Session, extra = 0) => {
    const listed = children.get(lead.id) ?? [];
    // Ended failures stay in history and the project bar, never in a live handover group.
    const kids = roots.has(lead.id) ? listed.filter((s) => agentState(s) === 'running') : listed;
    const waiting = (s: Session) => asks(s.pending).length;
    let reported = childTotal(lead.children) - (listed.length - kids.length);
    let requests = lead.children?.needs_you ?? 0;
    for (const other of promoted.get(lead.id) ?? []) {
      reported -= Number(liveKid(other)) + childTotal(other.children);
      requests -= Number(waiting(other) > 0) + (other.children?.needs_you ?? 0);
    }
    const needs = waiting(lead) + Math.max(requests, kids.reduce((n, k) => n + waiting(k), 0));
    const n = Math.max(kids.length + extra, reported);
    return { lead, kids, n, needs };
  };
  const leads = (s: Session) => [s, ...(previous.get(s.id) ?? [])];
  const groups = (s: Session, extra?: (id: string) => number) => leads(s).map((lead) => group(lead, extra?.(lead.id)));
  return { owners, hidden, isCurrent, rowFor, groups, leads };
}
