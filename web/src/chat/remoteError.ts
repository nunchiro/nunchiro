import { parseWireRefusalCode } from '../wire/refusal';

/** Real core refusal templates, pinned to their Rust sources by chat-final-reasons.spec.ts. */
export const FINAL_CHAT_ERRORS: readonly string[] = [
  'chat log is not a regular file', 'oversized chat log record', 'invalid chat log event',
  'invalid chat log identity', 'invalid empty chat log', 'chat log count overflow', 'incomplete chat log',
  'invalid chat append event', 'oversized chat append event',
  'invalid chat data offset', 'invalid chat cursor relation',
  'invalid or oversized chat metadata', 'invalid chat metadata: {}', 'unsupported Stop store version',
  'invalid chat session id', 'invalid or unsupported chat metadata', 'transcript is not a regular file',
  'chat generation overflow', 'transcript outside session data root',
  'session not found', 'too many watched chat sessions', 'invalid remote chat page',
  'operation not granted', 'remote transport operation not permitted',
  'operation is local owner-only; remote forwarding is not permitted',
];

/** Everything outside the explicit FINAL list waits, including unfamiliar errors. */
export function remoteChatError(message: string): 'final' | 'wait' {
  const text = message.replace(/^machine [^:]+: /, '');
  const code = parseWireRefusalCode(text);
  if (code === 'session_not_found' || code === 'unsupported_version') return 'final';
  return FINAL_CHAT_ERRORS.some((template) => template.endsWith('{}') ? text.startsWith(template.slice(0, -2)) : text === template) ? 'final' : 'wait';
}
