import type { CoreClient } from '../api';

export type Style = 'balanced' | 'save' | 'one-plan' | 'all-plans' | 'quality-boost';
export type ConfigProposal =
  | { key: 'team.style'; value: Style; why: string }
  | { key: 'roles.model'; role: string; harness: string; model: string; why: string };
export type LibraryAction =
  | { do: 'list'; project?: string }
  | { do: 'stage'; path: string }
  | { do: 'apply'; item: string; expected: string }
  | { do: 'dismiss'; item: string }
  | { do: 'bot'; id: string }
  | { do: 'delegate'; id: string; project: string; expected: string; enabled: boolean }
  | { do: 'simulate'; project: string }
  | { do: 'forget_pace' }
  | { do: 'model_intel' }
  | { do: 'model_scout'; model: string; refresh?: boolean }
  | { do: 'model_ignore'; model: string }
  | { do: 'model_outcome'; model: string; cohort: string; level: string; outcome: string; kept_pct?: number };

const CONFIG_PROPOSE_OP = 'config_propose';

export async function library<R>(core: CoreClient, action: LibraryAction): Promise<R> {
  const reply = (await core.request({ op: 'library', action })) as { text: string };
  return action.do === 'stage' ? (reply.text as R) : JSON.parse(reply.text);
}

export async function proposeConfig(core: CoreClient, proposal: ConfigProposal): Promise<string> {
  const reply = (await core.request({ op: CONFIG_PROPOSE_OP, proposal })) as { text: string };
  return reply.text;
}
