// One project on two Macs is one block of the tree when the owner linked its folders, and only then. Pure, no page.
import { registerHooks } from 'node:module';
import { expect, test } from '@playwright/test';
import type { Session, TreeState } from '../src/types';

// The modules import their CSS, which Node cannot load.
registerHooks({ load: (url, context, next) => (url.endsWith('.css') ? { format: 'module', source: '', shortCircuit: true } : next(url, context)) });
const { byProject, isHere, joinRepos } = await import('../src/tree/joinRepos');
const { sidebarTree } = await import('../src/tree/allMachines');
const { buildTree, homeOf, place } = await import('../src/tree');
const { projectOf } = await import('../src/chrome/useProjectTabs');
const { projectCommands } = await import('../src/tree/commands');
const { lastAccount, likeNew } = await import('../src/NewSession');

let n = 0;
const session = (project: string, over: Partial<Session> = {}): Session => ({
  id: `m${++n}`,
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
const book = (projects: Record<string, string>, alias = 'book') => ({ local: false, alias, projects });
const blocks = (sessions: Session[], machines = [book({ '/here/shop': '/there/shop' })], added: string[] = []) => byProject(buildTree(joinRepos(sessions, machines), [], [], added));

test('a bare linked project joins only its own clone and keeps the remote name, pin and group order', () => {
  const local = { groups: [], folded: ['group:Work'], pins: [], added: ['/a/shop', '/b/shop'] };
  const tree = [
    { key: '/there/shop', name: 'Store', named: true, added: 0, pinned: true, group: ['Work', 0, 1] as const },
    { key: 'peer:notes', name: 'Notes', named: false, added: 1, pinned: false, group: ['Work', 0, 0] as const },
  ];
  const { live, layout } = sidebarTree([], [], [], local, [], [{ ...book({ '/a/shop': '/there/shop' }), tree }]);
  const [loose, work] = place(byProject(live), layout);
  expect(loose.open.map((g) => g.project)).toEqual(['/b/shop']);
  expect(work.pinned.map((g) => [g.project, g.name, g.addedOn])).toEqual([['/a/shop', 'Store', ['', 'book']]]);
  expect(work.open.map((g) => g.name)).toEqual(['Notes']);
  expect(layout.groups).toEqual([{ name: 'Work', projects: ['peer:notes', '/a/shop'] }]);
  expect(layout.folded).toEqual(['group:Work']);
  expect(local.groups).toEqual([]);
});

test('different folder names on linked sessions resolve the same way from either Mac', () => {
  for (const [here, there] of [['/a/shop', '/b/catalog'], ['/b/catalog', '/a/shop']]) {
    const machines = [{ ...book({ [here]: there }), tree: [] }];
    const sessions = joinRepos([session(here), session(there, { machine: 'book' })], machines);
    const { live } = sidebarTree(sessions, [], [], { groups: [], pins: [], folded: [] }, [], machines);
    expect(byProject(live).map((g) => [g.name, g.main.length])).toEqual([['catalog', 2]]);
  }
});

test('a linked folder joins: the other Mac\'s main and worktree sessions stand in this Mac\'s block, each once', () => {
  const [mine, main, wt] = [session('/here/shop'), session('/there/shop', { machine: 'book' }), session('/there/wt/a', { machine: 'book', repo: '/there/shop' })];
  const got = blocks([mine, main, wt]);
  expect(got.map((g) => g.project)).toEqual(['/here/shop']);
  expect(got[0].main.map((s) => s.id)).toEqual([mine.id, main.id]);
  expect(got[0].worktrees.map((w) => [w.path, w.sessions.map((s) => s.id)])).toEqual([['/there/wt/a', [wt.id]]]);
});

test('no link, no join: an equal name, another machine\'s link, a folder inside the linked one, two folders linked to one', () => {
  const there = session('/there/shop', { machine: 'book' });
  for (const machines of [[], [book({})], [book({ '/here/shop': '/there/shop' }, 'mini')], [book({ '/here/shop': '/there' })], [book({ '/here/shop': '/there/shop', '/here/shop-2': '/there/shop' })]])
    expect(blocks([session('/here/shop'), there], machines).map((g) => g.project)).toEqual(['/here/shop', '/there/shop']);
  // A session of this Mac at that same path is this Mac's own project.
  expect(joinRepos([session('/there/shop')], [book({ '/here/shop': '/there/shop' })])[0].joined).toBeUndefined();
});

test('an equal path is no link: a folder there with the path of a linked folder here has a block of its own', () => {
  const [mine, linked, other] = [session('/here/shop'), session('/there/shop', { machine: 'book' }), session('/here/shop', { machine: 'book' })];
  const got = blocks([mine, linked, other]);
  expect(got.map((g) => [g.project, g.main.map((s) => s.id)])).toEqual([['/here/shop', [mine.id, linked.id]], ['/here/shop', [other.id]]]);
  expect(got.map((g) => isHere(g, ['/here/shop']))).toEqual([true, false]);
  // In a project group both stand in it, and neither is lost.
  const tree: TreeState = { groups: [{ name: 'Work', projects: ['/here/shop'] }], pins: [], folded: [] };
  expect(place(got, tree).flatMap((pg) => [...pg.pinned, ...pg.open]).length).toBe(2);
});

test('the join changes no fact a right is read from', () => {
  const s = session('/there/shop', { machine: 'book' });
  const [j] = joinRepos([s], [book({ '/here/shop': '/there/shop' })]);
  expect(j).toEqual({ ...s, joined: '/here/shop' });
  const same = [session('/here/shop')];
  expect(joinRepos(same, [book({ '/here/shop': '/there/shop' })])).toBe(same); // nothing joined: no new list, no extra draw
});

test('tabs and the palette follow the block; Remove stays off while the other Mac has a session', () => {
  const [j] = joinRepos([session('/there/shop', { machine: 'book' })], [book({ '/here/shop': '/there/shop' })]);
  expect(homeOf(j)).toBe('/here/shop');
  expect(projectOf(j.id, new Map([[j.id, j]]), {})).toBe('/here/shop');
  const tree: TreeState = { groups: [], pins: ['/here/shop'], folded: [] };
  const cmds = projectCommands({ tree, menuProject: null } as unknown as Parameters<typeof projectCommands>[0], j, [j]);
  expect(cmds.find((c) => c.id === 'project.remove')?.enabled).toBe(false);
  expect(cmds.find((c) => c.id === 'project.pin')?.title).toBe('tree.unpin');
});

test('a block has a folder here with a session of this Mac, a link or an added folder; another Mac\'s own block has none', () => {
  const there = session('/there/shop', { machine: 'book' });
  const here = (g: Parameters<typeof isHere>[0][], added: string[] = []) => g.map((x) => isHere(x, added));
  expect(here(blocks([session('/here/shop'), there]))).toEqual([true]);
  expect(here(blocks([there]))).toEqual([true]);
  expect(here(blocks([there], []))).toEqual([false]);
  expect(here(blocks([there], [], ['/there/shop']), ['/there/shop'])).toEqual([true]);
  expect(here(blocks([], [], ['/here/blog']))).toEqual([true]);
});

test('a start here takes its account, model and effort from this Mac\'s sessions only', () => {
  const work = { id: 'w', agent: 'claude', label: 'Work', default: false } as Parameters<typeof lastAccount>[3][number];
  const far = session('/here/shop', { machine: 'book', account: 'Work', ...({ model: 'opus', effort: 'low' } as object) });
  const mine = session('/here/shop', { ...({ model: 'sonnet', effort: 'high' } as object) });
  expect(lastAccount([mine, far], 'claude', '/here/shop', [work])).toBeNull();
  expect(likeNew(null, [far], 'claude', '/here/shop')).toEqual({ model: null, effort: null });
  // Also when the other Mac's session is the one in front.
  expect(likeNew(far, [mine, far], 'claude', '/here/shop')).toEqual({ model: 'sonnet', effort: 'high' });
  expect(lastAccount([{ ...mine, account: 'Work' }, far], 'claude', '/here/shop', [work])).toBe('Work');
});
