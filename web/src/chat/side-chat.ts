import type { Session } from '../types';

export const sideChatShown = (s: Session | null): s is Session =>
  !!s && s.state === 'running' && (s.kind === 'claude' || s.kind === 'codex' || (s.kind === 'acp' && !!s.acp_agent));

export function sideChatArgs(source: Session, slot: string): string[] {
  const head =
    source.kind === 'claude'
      ? ['--permission-mode', 'plan']
      : source.kind === 'acp'
        ? [source.acp_agent!, '--nunchiro-read-only']
        : ['--sandbox', 'read-only'];
  return [...head, '--nunchiro-side-chat', source.id, slot];
}
