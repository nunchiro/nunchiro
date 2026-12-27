// A session in a linked git worktree stands in the block of its repository (`Session.repo`). Pure, no page.
import { registerHooks } from 'node:module';
import { expect, test } from '@playwright/test';
import { buildTree, withoutClosedHeads } from '../src/tree';
import type { Decision, Session, TreeState } from '../src/types';

// The modules import their CSS, which Node cannot load.
registerHooks({ load: (url, context, next) => (url.endsWith('.css') ? { format: 'module', source: '', shortCircuit: true } : next(url, context)) });
const { projectOf } = await import('../src/chrome/useProjectTabs');
const { projectCommands } = await import('../src/tree/commands');

const EMPTY: TreeState = { groups: [], pins: [], folded: [] };
let n = 0;
const session = (project: string, over: Partial<Session> = {}): Session => ({
  id: `r${++n}`,
  kind: 'claude',
  project,
  cwd: project,
  label: '',
  state: 'running',
  agent_version: null,
  untested: false,
  pid: 1,
  pending: [],
  attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 },
  ...over,
});
const groups = (sessions: Session[], added: string[] = [], board: Decision[] = []) => withoutClosedHeads(buildTree(sessions, sessions.map((s) => s.id), board, added), { ...EMPTY, added }).flatMap((m) => m.groups);
const byId = (...sessions: Session[]) => new Map(sessions.map((s) => [s.id, s]));

test('a list of many worktree folders is one head for each real repository, and every session is still in the tree', () => {
  const shop = ['/w/a', '/w/b', '/w/c', '/disk/review-1', '/disk/review-2', '/r/shop/.wt/d', '/w/e', '/w/f', '/w/g'].map((p, i) => session(p, { repo: '/r/shop', label: i ? '' : 'Fix the cart' }));
  const all = [...shop, session('/r/shop'), session('/r/blog'), session('/w/blog-1', { repo: '/r/blog' }), session('/home-of-nobody')];
  const got = groups(all);
  expect(got.map((g) => g.project)).toEqual(['/r/shop', '/r/blog', '/home-of-nobody']);
  expect(got.flatMap((g) => [...g.main, ...g.worktrees.flatMap((w) => w.sessions)]).map((s) => s.id).sort()).toEqual(all.map((s) => s.id).sort());
  expect(got[0].main).toHaveLength(1);
  expect(got[0].worktrees.map((w) => w.name).slice(0, 2)).toEqual(['Fix the cart', 'b']);
});

test('a repository with only worktree sessions is their head; one started in a subfolder shares its worktree row', () => {
  const [g, ...more] = groups([session('/w/a', { repo: '/r/shop' }), session('/w/a', { repo: '/r/shop', cwd: '/w/a/web' })]);
  expect(more).toEqual([]);
  expect([g.project, g.name, g.main.length]).toEqual(['/r/shop', 'shop', 0]);
  expect(g.worktrees.map((w) => [w.path, w.sessions.length])).toEqual([['/w/a', 2]]);
});

test('two clones stay two heads, and another Mac keeps its own block', () => {
  const got = buildTree([session('/r/shop'), session('/r/shop-2'), session('/w/a', { repo: '/r/shop', machine: 'mini' })], []);
  expect(got.map((m) => [m.name, m.groups.map((g) => g.project)])).toEqual([['this Mac', ['/r/shop', '/r/shop-2']], ['mini', ['/r/shop']]]);
});

test('an added worktree folder is no second head while a session names its repository, and returns when none does', () => {
  const live = session('/w/a', { repo: '/r/shop' });
  expect(groups([live], ['/w/a']).map((g) => g.project)).toEqual(['/r/shop']);
  // What the user added does not leave with its last session's close.
  expect(groups([{ ...live, state: 'closed' }], ['/w/a']).map((g) => g.project)).toEqual(['/r/shop']);
  expect(groups([{ ...live, state: 'closed' }])).toEqual([]);
  expect(groups([], ['/w/a']).map((g) => g.project)).toEqual(['/w/a']);
});

test('a board ask on a worktree path is in the block of its repository', () => {
  const ask = { id: 'b1', session_id: '', scope: '/w/a', kind: 'board', text: 'Which?', observed_at: 1, choices: [] } as unknown as Decision;
  const [g] = groups([session('/w/a', { repo: '/r/shop' })], [], [ask]);
  expect([g.project, g.items.map((d) => d.id)]).toEqual(['/r/shop', ['b1']]);
});

test('a worktree session\'s tab belongs to its repository, also a tab saved under the worktree path', () => {
  const s = session('/w/a', { repo: '/r/shop' });
  expect(projectOf(s.id, byId(s), {})).toBe('/r/shop');
  expect(projectOf('gone', byId(s), { gone: '/w/a' })).toBe('/r/shop');
  expect(projectOf('gone', byId(s), { gone: '/r/blog' })).toBe('/r/blog');
});

test('the palette files and names the repository, not the worktree', () => {
  const s = session('/w/a', { repo: '/r/shop' });
  const sent: unknown[] = [];
  const pt = { tree: { ...EMPTY, pins: [] }, menuProject: null, edit: async (e: unknown) => (sent.push(e), null), setAsk: (a: unknown) => sent.push(a) } as unknown as Parameters<typeof projectCommands>[0];
  const run = (id: string) => projectCommands(pt, s, [s]).find((c) => c.id === id)!.run();
  for (const id of ['project.pin', 'project.rename', 'group.move', 'project.remove']) run(id);
  expect(sent).toEqual([{ op: 'pin', project: '/r/shop', pinned: true }, { kind: 'name', project: '/r/shop' }, { kind: 'move', project: '/r/shop' }, { kind: 'remove', project: '/r/shop' }]);
});
