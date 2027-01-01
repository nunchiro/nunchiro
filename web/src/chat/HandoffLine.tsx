import { AgentLogo } from '../tree/AgentLogo';
import { idName, modelLabel, reportedLabel } from '../picker/catalog';
import type { Session, SendRow } from '../types';
import { agentName, type Member } from './conversation';
import { useReported } from './ContextRing';
import type { Row } from './model';

export type Section = { session: Member; incoming?: SendRow };

/** A resumed transcript already contains the earlier run. A hand-off back can instead reuse a
 * live transcript: the target's retained sends identify the two visits to that same session. */
export function sections(links: Session[]): Section[] {
  const current = links.at(-1)!;
  const members = links.filter((s) => s === current || !links.some((x) => x.resumed_from?.includes(s.id)));
  const transfers = members.flatMap((target) => {
    const log = (target as Session & { send_log?: SendRow[] }).send_log ?? [];
    return log.flatMap((send) => {
      if (send.sender !== 'user' || !send.submit || ['failed', 'canceled'].includes(send.status)) return [];
      const prefix = /^Handoff from .* \(\d+ turns?, session ([^)]+)\)/.exec(send.content)?.[1];
      if (!prefix) return [];
      const sources = members.filter((s) => s !== target && s.id.startsWith(prefix));
      return sources.length === 1 ? [{ source: sources[0], target, send }] : [];
    });
  }).sort((a, b) => a.send.at - b.send.at);
  const path: Section[] = [];
  for (const { source, target, send } of transfers) {
    if (path.at(-1)?.session !== source) path.push({ session: source });
    path.push({ session: target, incoming: send });
  }
  if (path.at(-1)?.session === current && members.every((s) => path.some((part) => part.session === s))) return path;
  // Older snapshots can lack the send or its original header. Preserve the conversation's member order.
  return members.map((session) => ({ session, incoming: transfers.findLast((x) => x.target === session)?.send }));
}

/** A return begins with the recorded hand-off message. Never use a cursor from another session. */
export function startOf(rows: Row[], section: Section): number {
  if (!section.incoming) return 0;
  return rows.findIndex((r) => r.kind === 'user' && r.text.trim() === section.incoming!.content.trim());
}

function identity(s: Member, reported: string) {
  const provider = agentName(s.kind, s.acp_agent);
  const id = s.model || reported;
  const name = modelLabel(s.kind, id) || reportedLabel(s.kind, id) || (id && (s.kind === 'acp' ? idName(id) : id)) || provider;
  const label = name === provider ? name : `${provider} ${name}`;
  return { label, mark: <span className="conv-agent"><AgentLogo kind={s.kind} name={s.acp_agent ?? undefined} size={16} /><span>{name}</span></span> };
}

export function HandoffLine({ from, to }: { from: Section; to: Section }) {
  const a = identity(from.session, useReported(from.session.id, 'model'));
  const b = identity(to.session, useReported(to.session.id, 'model'));
  const at = to.incoming?.at ?? to.session.started_at;
  const time = at ? new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }) : '';
  const label = `${a.label} → ${b.label}${time ? ' · ' + time : ''}`;
  return (
    <div className="conv-div" role="separator" title={label} aria-label={label}>
      {a.mark} → {b.mark}{time && <time>· {time}</time>}
    </div>
  );
}
