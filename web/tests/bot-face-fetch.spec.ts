// How the window asks for the portrait of a bot on another Mac: which Mac, when, and what it accepts. In Node, from the
// window's own module (no page, no core); the rows are in bot-faces-linked.spec.ts.
import { createHash } from 'node:crypto';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { createServer, type ViteDevServer } from 'vite';

type Linked = { machine: string; away: boolean };
type Ask = { op: string; machine?: string; request?: { sha16: string } };
let vite: ViteDevServer;
let setFleet: (fleet: object) => void;
let fetchFace: (kind: 'bot', id: string, sha256: string, linked: Linked) => Promise<string | null>;
/** The requests for a portrait in order, each with the function that answers it. */
let asked: { machine: string; sha16: string; answer: (png?: Buffer) => void }[];

test.beforeAll(async () => {
  vite = await createServer({ root: path.join(import.meta.dirname, '..'), configFile: path.join(import.meta.dirname, '../vite.config.ts'), logLevel: 'error', appType: 'custom', optimizeDeps: { noDiscovery: true }, server: { middlewareMode: true, hmr: false, watch: null } });
  fetchFace = (await vite.ssrLoadModule('/src/bots/faceRpc.ts')).fetchFaceDataUrl;
  setFleet = (await vite.ssrLoadModule('/src/machines/fleet.ts')).setFleet;
  const { refreshTeam } = await vite.ssrLoadModule('/src/lead/lead.ts');
  await refreshTeam({
    request: (r: Ask) =>
      r.op === 'remote'
        ? new Promise((done, fail) => asked.push({ machine: r.machine!, sha16: r.request!.sha16, answer: (png) => (png ? done({ png_b64: png.toString('base64') }) : fail(new Error('gone'))) }))
        : Promise.resolve({ teammates: [], home: '' }),
  });
});
test.beforeEach(() => void (asked = []));
test.afterAll(() => vite?.close());

/** The list of Macs of the window: nothing is asked of another Mac before it is there, nor of one that is not in it. */
const macs = (loaded = true, ids = ['mini', 'one', 'two', 'old']) => setFleet({ machines: loaded ? ids.map((id) => ({ id, local: false, online: true })) : [], runsOn: 'this', loaded });
test.beforeEach(() => macs());

let made = 0;
/** A picture that this window does not carry, another one at each call. */
const picture = (size = 600) => {
  const png = Buffer.alloc(size, 0x7a);
  png.writeUInt32BE(++made);
  return { png, sha: createHash('sha256').update(png).digest('hex'), url: `data:image/png;base64,${png.toString('base64')}` };
};
const on = (machine: string, away = false): Linked => ({ machine, away });
const requests = (n: number) => expect.poll(() => asked.length, { timeout: 3000 }).toBe(n);
/** What came within a second; 'waits' for a request without an end. */
const soon = (p: Promise<string | null>) => Promise.race([p, new Promise((r) => setTimeout(() => r('waits'), 1000))]);

test('face_fetch_two_macs: a Mac that is away does not stop the one that answers', async () => {
  const { png, sha, url } = picture();
  const far = fetchFace('bot', 'a', sha, on('old', true));
  const near = fetchFace('bot', 'a', sha, on('mini'));
  expect(await soon(far)).toBeNull();
  await requests(1);
  expect(asked[0]!.machine).toBe('mini');
  asked[0]!.answer(png);
  expect(await soon(near)).toBe(url);
});

test('face_fetch_refused: a Mac that refuses does not decide for another Mac', async () => {
  const { png, sha, url } = picture();
  const [first, second] = [fetchFace('bot', 'a', sha, on('one')), fetchFace('bot', 'a', sha, on('two'))];
  await requests(2);
  for (const a of asked) a.answer(a.machine === 'two' ? png : undefined);
  expect(await soon(first)).toBeNull();
  expect(await soon(second)).toBe(url);
});

test('face_fetch_shared: a finished picture is not asked for again, on no Mac', async () => {
  const { png, sha, url } = picture();
  const first = fetchFace('bot', 'a', sha, on('mini'));
  await requests(1);
  asked[0]!.answer(png);
  expect(await soon(first)).toBe(url);
  expect(await soon(fetchFace('bot', 'b', sha, on('old')))).toBe(url);
  expect(asked).toHaveLength(1);
});

test('face_fetch_queued: a request that waits for its turn is not sent to a Mac that went away', async () => {
  const [p1, p2, p3] = [picture(), picture(), picture()];
  const held = [fetchFace('bot', 'a', p1.sha, on('mini')), fetchFace('bot', 'b', p2.sha, on('mini'))];
  await requests(2);
  const third = fetchFace('bot', 'c', p3.sha, on('mini'));
  void fetchFace('bot', 'c', p3.sha, on('mini', true)); // the row is drawn again: the Mac is away
  for (const a of asked) a.answer();
  await Promise.all(held);
  expect(await soon(third)).toBeNull();
  expect(asked).toHaveLength(2);
});

test('face_fetch_no_row: a request whose row is gone is not sent to a Mac that went away', async () => {
  const machines = (online: boolean) => setFleet({ machines: [{ id: 'mini', local: false, online }], runsOn: 'this', loaded: true });
  machines(true);
  const [p1, p2, p3] = [picture(), picture(), picture()];
  const held = [fetchFace('bot', 'a', p1.sha, on('mini')), fetchFace('bot', 'b', p2.sha, on('mini'))];
  await requests(2);
  const third = fetchFace('bot', 'c', p3.sha, on('mini'));
  machines(false); // no row says it
  for (const a of asked) a.answer();
  await Promise.all(held);
  expect(await soon(third)).toBeNull();
  expect(asked).toHaveLength(2);
  machines(true);
});

test('face_fetch_no_list: nothing is asked before the list of Macs is there', async () => {
  const { png, sha, url } = picture();
  macs(false);
  expect(await soon(fetchFace('bot', 'a', sha, on('mini')))).toBeNull();
  expect(asked).toHaveLength(0);
  macs();
  const then = fetchFace('bot', 'a', sha, on('mini'));
  await requests(1);
  asked[0]!.answer(png);
  expect(await soon(then)).toBe(url);
});

test('face_fetch_forgotten: a Mac that is not in the list is not asked', async () => {
  macs(true, ['one']);
  expect(await soon(fetchFace('bot', 'a', picture().sha, on('mini')))).toBeNull();
  expect(asked).toHaveLength(0);
});

test('face_fetch_back: a Mac that comes back is asked again, whatever the earlier request says', async () => {
  const { png, sha, url } = picture();
  const before = fetchFace('bot', 'a', sha, on('mini'));
  await requests(1);
  void fetchFace('bot', 'a', sha, on('mini', true));
  const after = fetchFace('bot', 'a', sha, on('mini'));
  await requests(2);
  asked[0]!.answer();
  expect(await soon(before)).toBeNull();
  asked[1]!.answer(png);
  expect(await soon(after)).toBe(url);
});

for (const [size, taken] of [[256 * 1024, true], [256 * 1024 + 2, false]] as const)
  test(`face_fetch_size: a picture of ${size} bytes is ${taken ? 'taken' : 'refused'}`, async () => {
    const { png, sha, url } = picture(size);
    const got = fetchFace('bot', 'a', sha, on('mini'));
    await requests(1);
    asked[0]!.answer(png);
    expect((await soon(got)) === url).toBe(taken);
  });
