// NewSession's model and effort inheritance, apart so the PR dialog's Issues tab (and Node-side specs that import it) do
// not pull in NewSession.tsx and its CSS.
import type { WithLog } from './picker/Picker';
import type { AgentKind, Session } from './types';
import { currentFeature } from './settings/useFeatureSetting';
import { isOff, MODELS_OFF, newDefaults } from './settings/agents/newDefaults';
import { efforts } from './picker/catalog';

/** Model and effort as V1A-10's `startLike`: what Settings > Agents set for this project (ticket 223), else the current
 * session's when it is this agent, else those of the newest session of this agent in the folder, else the agent's own.
 * Another Mac's session gives none: its accounts and models are that Mac's. */
export function likeNew(current: Session | null, ordered: Session[], kind: AgentKind, project: string) {
  const s = (current?.kind === kind && !current.machine ? current : [...ordered].reverse().find((x) => x.kind === kind && x.project === project && !x.machine)) as WithLog | undefined;
  const set = newDefaults(kind, project);
  // Ticket 357: a model turned off is not inherited from an earlier session; a stored default keeps working until changed.
  const off = isOff(currentFeature(MODELS_OFF), kind, s?.model);
  const model = set.model ?? (off ? null : (s?.model ?? null));
  const effort = set.effort ?? (set.model || off ? null : (s?.effort ?? null));
  // An inherited effort may not exist on a model from the settings.
  return { model, effort: efforts(kind, model).some((e) => e.value === effort) ? effort : null, ...(set.args ? { args: set.args } : {}) };
}
