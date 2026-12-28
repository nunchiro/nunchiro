// OD28-01d: a session no one has said anything to yet changes agent or model by starting anew, with no hand-off. The
// models each agent can start on are read here too, for the start screen (chat/LandingChips.tsx) and the composer's chip.
import type { AcpRow, CoreClient } from '../api';
import { agentName } from '../chat/conversation';
import { heldIds } from '../chat/held';
import { causeText } from '../chat/problemCause';
import { docT, OwnWords } from '../errors';
import { quickStart, type QuickKind } from '../NewSession';
import type { AgentPermissions } from '../settings/accounts/sections';
import { modelChoices, newDefaults, readPermissions, type useCustomModels } from '../settings/agents/newDefaults';
import type { AgentKind, Session } from '../types';
import { CLAUDE_ORDER, efforts, type Option, type Pick } from './catalog';
import { keepMode } from './keep';

export { MODE_ARGS } from './keep';

/** The models a new session of `kind` can start on, "Default" first and Claude's in the composer's order (Opus first). */
export function startModels(kind: AgentKind, custom: ReturnType<typeof useCustomModels>, acp?: AcpRow): Option[] {
  if (kind === 'shell') return [];
  if (kind === 'acp') return [{ value: null, label: '' }, ...(acp?.models ?? [])];
  const listed = modelChoices(kind, custom);
  if (kind !== 'claude') return listed;
  return [...listed.filter((o) => o.value === null), ...CLAUDE_ORDER.flatMap((a) => listed.filter((o) => o.value === a)), ...listed.filter((o) => o.value !== null && !CLAUDE_ORDER.includes(o.value))];
}

/** Its thinking levels, "Default" first; empty when the agent lists none. */
export function startLevels(kind: AgentKind, model: Pick, acp?: AcpRow): Option[] {
  if (kind === 'shell') return [];
  if (kind === 'acp') return acp?.efforts?.length ? [{ value: null, label: '' }, ...acp.efforts] : [];
  return efforts(kind, model);
}

type Sent = { submit?: boolean; status: string };
type Facts = Session & { send_log?: Sent[]; send_queue?: Sent[]; conversation?: string };

/** What the snapshot alone can say: no turn ran, no message is on its way, and nothing a new start would drop (a seat, a
 *  lead, a lock, a remote machine, an earlier conversation). The transcript has the last word (`handoff_preview`): a
 *  message typed in the terminal leaves no send row. */
export function maybeFresh(session: Session): boolean {
  const s = session as Facts;
  return (
    s.kind !== 'shell' &&
    s.state === 'running' &&
    !s.completion_seq &&
    !s.auto_label &&
    !s.attention.working &&
    // A model switch and a key press are rows too, but only a submitted one is a message.
    ![...(s.send_log ?? []), ...(s.send_queue ?? [])].some((r) => r.submit && r.status !== 'failed' && r.status !== 'canceled') &&
    !heldIds().includes(s.id) &&
    !s.conversation &&
    !s.resumed_from?.length &&
    !(s.machine || s.teammate || s.parent || s.side_chat || s.account_tab || s.home_lock || s.read_only || s.no_mcp || s.grants_bot)
  );
}

/** Sessions a new start is about to replace. The composer sends them nothing (chat/useComposerSend.ts): the words stay in
 *  the box and move with the draft. A check after the start is too late, as a send waits on the socket behind it. */
export const leaving = new Set<string>();

/** Starts the picked agent and model in `s`'s folder, in `s`'s permission mode or a stricter one (`keepMode`). Returns
 *  the new session, for the caller to move the tab to and then close `s`; 'mode' when the agent cannot start that strict
 *  (nothing starts); 'kept' when a message reached `s` another way while the start ran (typed in its terminal, which
 *  leaves no send row but is in the transcript: the new one is closed again); nothing when the agent may not start
 *  (quickStart says why). A refused start throws and leaves `s`. */
export async function startInstead(core: CoreClient, sessions: Session[], s: Session, pick: { agent: string; model: Pick; effort: Pick }, anyway = false): Promise<Session | 'kept' | 'mode' | undefined> {
  // `s` last: a new session of its own agent takes its account.
  const ordered = [...sessions.filter((x) => x.id !== s.id), s];
  leaving.add(s.id); // before the first await: the Enter that closed the popover reaches the composer next
  try {
    const read = async () => ((await core.request({ op: 'snapshot' })) as { sessions: Session[] }).sessions.find((x) => x.id === s.id);
    const snap = await read();
    if (!snap || !maybeFresh(snap)) return 'kept';
    // The mode as it is now, not as the popover drew it: a pick right after a stricter mode keeps that one.
    const mode = keepMode(snap, pick.agent, await readPermissions<AgentPermissions>(core).catch(() => null), newDefaults('claude', s.project).args?.[1]);
    if (!mode) return 'mode';
    const next = await quickStart(core, ordered, null, pick.agent as QuickKind, s.project, anyway, false, { instead: true, model: pick.model, effort: pick.effort, ...mode, ...(s.cwd !== s.project ? { folder: s.cwd } : {}) });
    if (!next) return;
    // An older core answers a start that failed with a failed session: it keeps its card, and `s` keeps its place.
    if (next.state === 'failed') throw new OwnWords(next.problem ? causeText(docT(), next.problem, { name: agentName(next.kind, next.acp_agent), program: next.kind === 'acp' ? null : next.kind }) : docT()('dialog.worktree.notRunning'));
    if (s.label && !s.auto_label) await core.label(next.id, s.label);
    // Checked last, right before the caller closes `s`.
    const now = await read();
    const said = !now || !maybeFresh(now) || (await core.handoffPreview(s.id).then((r) => (r as { prompts?: number }).prompts !== 0, () => true));
    if (said) {
      await core.request({ op: 'close', id: next.id });
      return 'kept';
    }
    return next;
  } finally {
    leaving.delete(s.id); // the caller moves the tab in the same tick
  }
}
