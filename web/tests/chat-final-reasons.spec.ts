// Pin the remote FINAL policy to real core refusals; stale wording and invented entries must fail.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import * as policy from '../src/chat/remoteError';
import { CORE_REFUSAL_CODES, REMOTE_REFUSAL_CODES, HANDS_REFUSAL_CODES } from '../src/wire/refusal';
import { CORE_SRC, coreReasons } from './core-reasons';

const FINAL: Record<string, string[]> = {
  'chat/log.rs': [
    'chat log is not a regular file', 'oversized chat log record', 'invalid chat log event',
    'invalid chat log identity', 'invalid empty chat log', 'chat log count overflow', 'incomplete chat log',
    'invalid chat append event', 'oversized chat append event',
    'invalid chat data offset', 'invalid chat cursor relation',
  ],
  'chat/persistence.rs': [
    'invalid or oversized chat metadata', 'invalid chat metadata: {}', 'unsupported Stop store version',
    'invalid chat session id', 'invalid or unsupported chat metadata', 'transcript is not a regular file',
    'chat generation overflow',
  ],
  'waiting/transcript.rs': ['transcript outside session data root'],
  'sessions/read.rs': ['session not found'],
  'http/remote_tab.rs': ['too many watched chat sessions'],
  'machines/chat_relay.rs': ['invalid remote chat page'],
  'machines.rs': ['operation not granted', 'remote transport operation not permitted'],
  'server/remote.rs': ['operation is local owner-only; remote forwarding is not permitted'],
};

test('chat final reasons: every FINAL text still comes from the named core source', () => {
  const reasons = coreReasons();
  for (const [file, templates] of Object.entries(FINAL)) for (const template of templates) {
    let reason = reasons.find((r) => r.file === file && r.template === template);
    // This refusal is returned through a named closure, outside core-reasons.ts's literal scan.
    if (file === 'waiting/transcript.rs') {
      const source = fs.readFileSync(path.join(CORE_SRC, file), 'utf8');
      const offset = source.indexOf(JSON.stringify(template));
      expect(offset, `${file}: missing refusal ${template}`).toBeGreaterThanOrEqual(0);
      reason = { file, line: source.slice(0, offset).split('\n').length, text: template, template };
    }
    expect(reason, `${file}: missing refusal ${template}; update the policy with the core wording`).toBeDefined();
    if (!reason) continue;
    for (const text of [reason.text, `machine macbook: ${reason.text}`])
      expect(policy.remoteChatError(text), `${file}:${reason.line}: ${text}`).toBe('final');
  }
  const declared = (policy as typeof policy & { FINAL_CHAT_ERRORS?: readonly string[] }).FINAL_CHAT_ERRORS;
  expect(declared && [...declared].sort(), 'the FINAL list contains only these source-backed refusals').toEqual(Object.values(FINAL).flat().sort());
});

test('chat final reasons: supported wire codes are source-backed; all other codes wait', () => {
  const wire = fs.readFileSync(new URL('../../crates/nunchiro-wire/src/refusal.rs', import.meta.url), 'utf8');
  for (const code of ['unsupported_version', 'session_not_found']) {
    const offset = wire.indexOf(`=> "${code}"`);
    expect(offset, `wire/refusal.rs: missing code ${code}`).toBeGreaterThanOrEqual(0);
    expect(policy.remoteChatError(`${code}: peer refusal`), `wire/refusal.rs:${wire.slice(0, offset).split('\n').length}`).toBe('final');
  }
  for (const code of [...CORE_REFUSAL_CODES, ...REMOTE_REFUSAL_CODES, ...HANDS_REFUSAL_CODES]) {
    if (code === 'unsupported_version' || code === 'session_not_found') continue;
    expect(policy.remoteChatError(`${code}: peer refusal`), code).toBe('wait');
  }
});

test('chat final reasons: unlisted and invented unreadable texts wait', () => {
  // A fresh subscribe changes its cursor/range, unlike repairing an unreadable log.
  for (const text of ['invalid chat cursor', 'invalid chat log range', 'chat log not readable', 'chat page is unreadable', 'session imaginary not found', 'not_allowed: read failed', 'Permission denied (os error 13)', 'unrecognized peer error', 'too many requests wait for this machine', 'machine macbook: invalid or oversized remote reply (8 MiB limit): bad JSON'])
    expect(policy.remoteChatError(text), text).toBe('wait');
});
