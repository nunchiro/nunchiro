import type { CoreClient } from '../api';

export type Style = 'balanced' | 'save' | 'one-plan' | 'all-plans' | 'quality-boost';
export type LibraryAction =
  | { do: 'list'; project?: string }
  | { do: 'stage'; path: string }
  | { do: 'apply'; item: string; expected: string }
  | { do: 'dismiss'; item: string }
  | { do: 'bot'; id: string }
  | { do: 'delegate'; id: string; project: string; expected: string; enabled: boolean }
  | { do: 'simulate'; project: string }
  | { do: 'forget_pace' };

export async function library<R>(core: CoreClient, action: LibraryAction): Promise<R> {
  const reply = (await core.request({ op: 'library', action })) as { text: string };
  return action.do === 'stage' ? (reply.text as R) : JSON.parse(reply.text);
}
