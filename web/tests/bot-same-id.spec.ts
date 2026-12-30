// Two Macs can have the same id for different bots, and the same path for a folder. A session of another Mac is never the
// seat of a bot here. In Node, from the window's own modules (no page, no core); the rows are in bot-faces-linked.spec.ts.
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { createServer, type ViteDevServer } from 'vite';

let vite: ViteDevServer;
const load = (file: string) => vite.ssrLoadModule(file);
test.beforeAll(async () => {
  vite = await createServer({ root: path.join(import.meta.dirname, '..'), configFile: path.join(import.meta.dirname, '../vite.config.ts'), logLevel: 'error', appType: 'custom', optimizeDeps: { noDiscovery: true }, server: { middlewareMode: true, hmr: false, watch: null } });
});
test.afterAll(() => vite?.close());

const ID = 'bot-1';
const rest = { waiting: false, failed: false, working: false, stale: false };
const row = (id: string, over: object = {}) => ({ id, kind: 'claude', project: '/n/app', cwd: '/n/app', label: id, state: 'running', pending: [], attention: rest, ...over });
const far = (over: object = {}) => row('far', { machine: 'mini', teammate: ID, ...over });
const team = { home: '/n/home', teammates: [{ id: ID, name: 'Ori', job: '', kind: 'claude', project: '/n/app', lead: true }], bots: [{ id: ID, name: 'Ori', face: { shape: 'bot', tile: 'slate' } }] };

test('same_id_rest: a resumable session of another Mac says nothing about the bot here', async () => {
  const { restKey } = await load('/src/lead/lead.ts');
  expect(restKey([far({ state: 'resumable' })], ID)).toBe('lead.notRunning');
  expect(restKey([row('near', { teammate: ID, state: 'resumable' })], ID)).toBe('mw.status.resumable');
});

test('same_id_worker: what a bot of another Mac started does not work for the Lead here', async () => {
  const { workingFor } = await load('/src/lead/lead.ts');
  const kid = row('kid', { machine: 'mini', parent: 'far' });
  expect(workingFor(kid, team, [far(), kid], [])).toBeNull();
  const near = [row('near', { teammate: ID }), row('kid', { parent: 'near' })];
  expect(workingFor(near[1], team, near, [])?.name).toBe('Ori');
});

test('same_id_eyes: the bot here rests while the one of another Mac works', async () => {
  const { eyesOf } = await load('/src/bots/bots.ts');
  const attention = { ...rest, working: true };
  expect(eyesOf([far({ attention })], ID)).toBe('rest');
  expect(eyesOf([row('near', { teammate: ID, attention })], ID)).toBe('work');
});

test('same_id_closed: a session here that ended is not replaced by one of another Mac', async () => {
  const { commandClosed } = await load('/src/chrome/closedTabs.ts');
  const ended = row('near', { teammate: ID, state: 'closed', closed_by_command: true });
  expect([...commandClosed(new Set(), [ended, far()])]).toEqual(['near']);
  expect([...commandClosed(new Set(), [ended, row('next', { teammate: ID })])]).toEqual([]);
});

test('same_id_room: the Lead of the room is a session here', async () => {
  const { seatsOf } = await load('/src/room/room.ts');
  const lead = (all: { id: string }[]) => seatsOf('/n/app', all, new Map(all.map((s) => [s.id, s])), ID).lead?.id;
  expect(lead([far(), row('near', { teammate: ID })])).toBe('near');
});

test('same_id_sender: a message of a bot of another Mac has the name of its session', async () => {
  const { whoSent } = await load('/src/queue/Knock.tsx');
  expect(whoSent('far', [far()], team)).toEqual({ name: 'far', face: undefined });
  expect(whoSent('near', [row('near', { teammate: ID })], team).name).toBe('Ori');
});
