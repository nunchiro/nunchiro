// Which Mac holds a session (artifacts/mac.ts): cards and chat images ask here before they read.
import { expect, test } from '@playwright/test';
import { macOf, noteMacs } from '../src/artifacts/mac';
import type { Session } from '../src/types';

const s = (id: string, machine?: string) => ({ id, machine }) as Session;

test('artifact_mac: a session is unknown until a list names it, follows each list, and keeps its last answer', () => {
  expect(macOf('a')).toBeUndefined();
  // A file tab and an imported chat have no session: they are of this Mac.
  expect([macOf(), macOf('')]).toEqual(['', '']);
  noteMacs([s('a'), s('b', 'mini')]);
  expect([macOf('a'), macOf('b'), macOf('c')]).toEqual(['', 'mini', undefined]);
  noteMacs([s('b')]);
  expect([macOf('a'), macOf('b')]).toEqual(['', '']);
  noteMacs([s('a', 'mini')]);
  expect([macOf('a'), macOf('b')]).toEqual(['mini', '']);
});
