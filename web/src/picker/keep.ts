// OD28-01d: the permission mode a fresh-session switch starts in (fresh.ts). No imports but types, so a spec can load it.
import type { Mode } from '../chat/perm-chip';
import type { AgentPermissions } from '../settings/accounts/sections';
import type { AgentChoice } from '../settings/agents/newDefaults';
import type { CanonicalMode, Session } from '../types';

/** Claude's start arguments for each of its footer modes (also the start screen's, chat/LandingChips.tsx). */
export const MODE_ARGS: Record<Mode, string[]> = {
  manual: ['--permission-mode', 'manual'],
  'accept edits': ['--permission-mode', 'acceptEdits'],
  plan: ['--permission-mode', 'plan'],
  auto: ['--permission-mode', 'auto'],
  'bypass permissions': ['--dangerously-skip-permissions'],
};
/** Codex's start arguments when keeping a canonical mode stricter than its stored choice (core `agent_permission::codex_args`). */
export const CODEX_MODE_ARGS: Record<Exclude<CanonicalMode, 'full-access'>, string[]> = {
  plan: ['--sandbox', 'read-only', '-a', 'on-request', '-c', 'approvals_reviewer=user'],
  manual: ['-a', 'on-request', '-s', 'workspace-write', '-c', 'approvals_reviewer=user'],
  'accept-edits': ['-a', 'on-request', '-s', 'workspace-write', '-c', 'approvals_reviewer=user'],
  auto: ['--approve-for-me'],
};
const CLAUDE_MODE: Record<CanonicalMode, Mode> = { manual: 'manual', 'accept-edits': 'accept edits', plan: 'plan', auto: 'auto', 'full-access': 'bypass permissions' };
/** Strictest first. Plan is ahead of Manual: it changes nothing at all. */
const STRICT: CanonicalMode[] = ['plan', 'manual', 'accept-edits', 'auto', 'full-access'];
const looser = (a: CanonicalMode, b: CanonicalMode) => STRICT.indexOf(a) > STRICT.indexOf(b);
/** The mode a stored choice starts an agent in (core `caps::canonical::from_choice`); `own` is the agent's own, not known here. */
const CHOICE: Record<AgentChoice, CanonicalMode | null> = { own: null, ask: 'manual', 'accept-edits': 'accept-edits', auto: 'auto', 'full-access': 'full-access' };
/** A Claude project default from the older New session setting (`newDefaults`). */
const LEGACY: Record<string, CanonicalMode> = { manual: 'manual', acceptEdits: 'accept-edits', plan: 'plan', auto: 'auto' };

/** How a new `agent` session keeps `s`'s permission mode: Claude's start arguments for it (lowered to Claude's own
 *  setting when that is stricter), or none for Codex and ACP agents, which start in their stored choice (a Codex start
 *  takes no arguments here, an ACP start its agent's name only); null when that start could be looser than `s` or than
 *  the agent's setting, or either is not known. Then the pick hands the chat over instead. `legacy` is Claude's
 *  unmigrated New session permission (`newDefaults('claude', project).args[1]`). */
export function keepMode(s: Session, agent: string, perms: AgentPermissions | null, legacy?: string): { args?: string[] } | null {
  if (!perms) return null;
  const now = s.canonical_mode;
  if (agent === 'claude') {
    // A mode not in the table would start with no mode argument at all.
    if (!now || !STRICT.includes(now)) return null;
    const old = LEGACY[legacy ?? ''];
    const stored = CHOICE[perms.claude];
    let cap = old && stored ? (looser(old, stored) ? stored : old) : (old ?? stored);
    // Left to Claude's own setting, which may be stricter than any mode passed here: only Plan, the strictest, is safe.
    if (!cap) return now === 'plan' ? { args: MODE_ARGS.plan } : null;
    // A locked Full access starts in Auto, as the core does.
    if (cap === 'full-access' && (perms.allow_full_access === false || perms.claude_bypass_disabled)) cap = 'auto';
    return { args: MODE_ARGS[CLAUDE_MODE[looser(now, cap) ? cap : now]] };
  }
  const acp = agent.startsWith('acp:') ? agent.slice(4) : undefined;
  const stored = acp ? (perms.acp_agents?.[acp] ?? perms.acp ?? 'own') : perms[agent as 'codex'];
  // The core starts a Codex left to its own setting in Auto while Full access is locked: maybe looser than its own.
  if (!stored || (!acp && stored === 'own' && perms.allow_full_access === false)) return null;
  // Codex has no Accept edits: the core starts it in Ask. Locked Full access steps down to Auto, as the core does.
  let starts: CanonicalMode | null = !acp && stored === 'accept-edits' ? 'manual' : CHOICE[stored];
  if (!acp && starts === 'full-access' && perms.allow_full_access === false) starts = 'auto';
  // The same Codex choice starts the same way, known or not (`own`).
  const same = !acp && s.kind === 'codex' && s.permission_mode === (stored === 'accept-edits' ? 'ask' : stored);
  const knownNow = !!now && STRICT.includes(now);
  if (same || now === 'full-access' || (knownNow && starts && !looser(starts, now))) return {};
  if (!acp && knownNow && starts && looser(starts, now)) return { args: CODEX_MODE_ARGS[now] };
  return null;
}
