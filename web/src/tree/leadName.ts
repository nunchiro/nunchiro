import { agentName } from '../chat/conversation';
import { readReported, useReported } from '../chat/ContextRing';
import { modelName } from '../lead/level';
import { mateHere, useTeamNow, type Team } from '../lead/lead';
import { idName, reportedLabel } from '../picker/catalog';
import type { WithLog } from '../picker/Picker';
import { sessionName } from '../sessionNames';

/** The role already has a badge. A default seat follows its model, while a chosen title stays. */
export function useLeadName(s?: WithLog) {
  const reported = useReported(s?.id, 'model');
  const team = useTeamNow();
  return leadName(s, team, reported);
}

export function leadName(s: WithLog | undefined, team: Team, reported = readReported(s?.id, 'model')) {
  if (!s) return '';
  if (s.label && !s.auto_label && s.label !== 'Lead') return sessionName(s);
  const mate = mateHere(s, team);
  if (mate) return mate.name;
  const id = s.model || reported;
  if (!id) return s.kind === 'acp' && s.acp_agent ? idName(s.acp_agent) : agentName(s.kind);
  const name = modelName(s.kind, id, s.acp_agent);
  return reportedLabel(s.kind, id) || (s.kind === 'acp' && name === id ? idName(id) : name);
}
