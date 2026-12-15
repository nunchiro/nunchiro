// Page-free unit checks for sideChatShown and sideChatArgs across Claude, Codex, ACP, and Shell sessions.
import { expect, test } from '@playwright/test';
import { sideChatArgs, sideChatShown } from '../src/chat/side-chat';
import type { Session } from '../src/types';

const makeSession = (overrides: Partial<Session>): Session =>
  ({
    id: 'sess-1',
    kind: 'acp',
    project: '/proj',
    cwd: '/proj',
    label: 'demo',
    state: 'running',
    agent_session_id: null,
    pid: 1234,
    attention: { working: false },
    pending: [],
    acp_agent: 'antigravity',
    ...overrides,
  }) as Session;

test('sideChatShown supports running ACP sessions (local and remote) and rejects shell, ended, or unnamed ACP', () => {
  expect(sideChatShown(makeSession({ kind: 'claude', acp_agent: null }))).toBe(true);
  expect(sideChatShown(makeSession({ kind: 'codex', acp_agent: null }))).toBe(true);
  expect(sideChatShown(makeSession({ kind: 'acp', acp_agent: 'antigravity', state: 'running' }))).toBe(true);
  expect(sideChatShown(makeSession({ kind: 'acp', acp_agent: 'antigravity', state: 'running', machine: 'macbook' }))).toBe(true);

  expect(sideChatShown(null)).toBe(false);
  expect(sideChatShown(makeSession({ kind: 'shell', acp_agent: null }))).toBe(false);
  expect(sideChatShown(makeSession({ kind: 'acp', acp_agent: 'antigravity', state: 'exited' }))).toBe(false);
  expect(sideChatShown(makeSession({ kind: 'acp', acp_agent: 'antigravity', state: 'closed' }))).toBe(false);
  expect(sideChatShown(makeSession({ kind: 'acp', acp_agent: null, state: 'running' }))).toBe(false);
});

test('sideChatArgs builds fixed read-only side-chat launch arguments per agent kind', () => {
  expect(sideChatArgs(makeSession({ id: 'c1', kind: 'claude', acp_agent: null }), 'slot-1')).toEqual([
    '--permission-mode',
    'plan',
    '--nunchiro-side-chat',
    'c1',
    'slot-1',
  ]);
  expect(sideChatArgs(makeSession({ id: 'x1', kind: 'codex', acp_agent: null }), 'slot-2')).toEqual([
    '--sandbox',
    'read-only',
    '--nunchiro-side-chat',
    'x1',
    'slot-2',
  ]);
  expect(sideChatArgs(makeSession({ id: 'a1', kind: 'acp', acp_agent: 'antigravity' }), 'slot-3')).toEqual([
    'antigravity',
    '--nunchiro-read-only',
    '--nunchiro-side-chat',
    'a1',
    'slot-3',
  ]);
});
