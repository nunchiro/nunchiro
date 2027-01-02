// The stages of the other Macs on the Board: read only, in lanes of their own, and never mixed with this Mac's plans.
import fs from 'node:fs';
import path from 'node:path';
import { CoreClient } from '../src/api';
import { isRoadUnsupported, readPlan } from '../src/board/road';
import { peerRoads } from '../src/board/peerRoads';
import { fleetFrom, type StatusReply } from '../src/machines/fleet';
import { Core, expect, REPO, test } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

const h = (c: string) => c.repeat(64);
const shots = path.join(REPO, '.scratch/shots');

test('a core that had no plans is asked again after a reconnect', async () => {
  let asked = 0;
  let answer: () => unknown = () => { throw new Error('unsupported_operation: unknown task operation'); };
  const core = CoreClient.forRequests(async () => (asked++, answer()));
  expect(await readPlan(core, '/p')).toBeNull();
  expect(await readPlan(core, '/p')).toBeNull();
  expect([asked, isRoadUnsupported(core)]).toEqual([1, true]);
  core.opened++;
  // The answer of the old connection comes after the new one opened: it says nothing about the new core.
  const late = readPlan(core, '/p');
  core.opened++;
  answer = () => ({ text: JSON.stringify({ stages: [] }) });
  const now = readPlan(core, '/p');
  expect([await late, await now, isRoadUnsupported(core)]).toEqual([null, { stages: [] }, false]);
  // An older core says the same without a code.
  const older = CoreClient.forRequests(async () => { throw new Error('choose a registered project'); });
  expect(await readPlan(older, '/p')).toBeNull();
});

test('the linked folder decides the project: a read-only link counts, and the same path of another project does not', () => {
  const stages = [{ name: 'One', cards: [] }];
  const note = (p: string, source = 'owner') => ({ path: p, state: 'ok', source, checked_at_ms: 0 });
  const machines = fleetFrom({ machines: [
    { machine: 'a', projects: { '/shop': '/orchard' }, roads: { projects: { '/orchard': { stages }, '/shop': { stages } } } },
    { machine: 'b', access: 'read-only', folders: { '/shop': note('/far'), '/barn': note('/left', 'excluded') }, roads: { projects: { '/far': { stages }, '/left': { stages } } } },
    { machine: 'c', projects: {}, folders: { '/shop': note('/gone') }, roads: { projects: { '/gone': { stages } } } },
  ] } as unknown as StatusReply).machines;
  const of = (only: string | null) => peerRoads(machines, ['/shop', '/barn'], only, (p) => p).map((r) => r.id);
  expect(of('/shop')).toEqual(['a:/orchard', 'b:/far']);
  expect(of('/barn')).toEqual([]);
  expect(of(null)).toEqual(['a:/orchard', 'a:/shop', 'b:/far', 'b:/left', 'c:/gone']);
});

test('a first stage that another window makes shows, also when the pointer rested on the Board then', async ({ app, core }) => {
  const [orchard, barn] = [core.project('orchard'), core.project('barn')];
  for (const p of [orchard, barn]) busyShell(core, p, 'Loose work');
  const road = (p: string, ...a: string[]) => core.cli('task', 'road', '--project', p, '--json', ...a);
  road(orchard, 'stage', 'add', 'Harvest');
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  const stop = (name: string) => board.locator(`.road-lane-stops button[data-stage="${name}"]`);
  await expect(stop('Harvest')).toBeVisible();
  await board.locator('.wcol').first().hover();
  road(barn, 'stage', 'add', 'Roof');
  await app.waitForTimeout(1000); // the event came and was held back
  // Another project and back, with the pointer still there: what was held back is not forgotten.
  for (const name of ['orchard', 'All projects']) {
    await board.locator('.bproj').dispatchEvent('click');
    await board.getByRole('option', { name }).dispatchEvent('click');
    await expect(board.locator('.bproj')).toContainText(name);
  }
  await app.mouse.move(0, 0);
  await expect(stop('Roof')).toBeVisible({ timeout: 15_000 });
});

test('stages of linked Macs: an own lane, the state of the last read, and no way to change a card', async ({ app, core }) => {
  const orchard = core.project('orchard');
  busyShell(core, orchard, 'Loose work');
  core.cli('task', 'road', '--project', orchard, '--json', 'stage', 'add', 'Harvest');
  core.cli('task', 'road', '--project', orchard, '--json', 'idea', 'add', 'Pick pears', 'Harvest');
  const writes: unknown[] = [];
  const stages = [{ name: 'Spring', kind: null, cards: [
    { id: h('a'), title: 'Plant plums', state: 'open', edges: { [h('b')]: { needs: true } } },
    { id: h('b'), title: 'Dig holes', state: 'done' },
    { id: h('c'), title: 'Buy a goat', state: 'idea', not_now: true },
  ] }];
  await overlay(app, {
    ops: { machine_status: () => ({
      type: 'machines', local: { display_name: 'Studio' },
      machines: [
        { machine: 'portable', channel: { state: 'up' }, projects: { [orchard]: '/far/orchard' }, roads: { projects: { '/far/orchard': { stages } } } },
        { machine: 'mini', channel: { state: 'down' }, projects: {}, tree: [{ key: h('e'), name: 'barn', named: false, added: 0, pinned: false }], roads: { old: 'failed', projects: { [h('e')]: { stages: [{ name: 'Roof', cards: [{ id: h('d'), title: 'Fix tiles', state: 'idea' }] }] } } } },
        { machine: 'attic', channel: { state: 'up' }, projects: {}, roads: { old: 'too_large', projects: {} } },
      ],
    }) },
    forward: { task: (r) => (r.operation === 'road' && (r.accept as string[])[0] !== 'show' && writes.push(r.accept), r) },
  });
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  const lanes = board.locator('.road-lane');
  await expect(lanes.locator('.blname')).toHaveText(['orchard', 'orchard', 'barn']);
  await expect(lanes.nth(0).locator('.road-lane-mac')).not.toHaveAttribute('title', /not shown/);
  await expect(lanes.nth(1)).toContainText('On portable');
  await expect(lanes.nth(1)).toContainText('1 of 3 done');
  await expect(lanes.nth(1).getByRole('img', { name: /^Spring/ })).toBeVisible();
  await expect(lanes.nth(1).locator('.road-lane-stops button')).toHaveCount(0);
  await expect(lanes.nth(2)).toContainText('On mini · offline · not up to date');
  await expect(lanes.nth(2).locator('.road-lane-mac')).toHaveAttribute('title', 'The stages on mini could not be read');
  await expect(board.getByText('The stages on attic are too large to send')).toBeVisible();

  const plum = board.locator('.road-card').filter({ hasText: 'Plant plums' });
  await expect(plum).not.toHaveAttribute('data-draggable', 'true');
  await expect(board.getByText('Buy a goat')).toHaveCount(0);
  await board.getByRole('button', { name: 'Not now 1' }).click();
  await expect(board.getByRole('button', { name: 'Buy a goat' })).toBeVisible();
  const dropOnGoat = async () => {
    const pears = board.locator('.road-card').filter({ hasText: 'Pick pears' });
    await expect(pears).toHaveAttribute('data-draggable', 'true');
    await pears.hover();
    await app.mouse.down();
    await board.locator('.road-card').filter({ hasText: 'Buy a goat' }).hover({ force: true });
    await app.mouse.up();
  };
  await dropOnGoat();
  const detail = board.getByRole('complementary', { name: 'Card detail' });
  for (const title of ['Plant plums', 'Buy a goat']) {
    await board.getByRole('button', { name: title, exact: true }).click();
    await expect(detail.locator('h2')).toHaveText(title);
    await expect(detail).toContainText('On portable');
    await expect(detail.locator('footer button')).toHaveCount(0);
    await expect(detail.getByRole('button', { name: 'Write a decision' })).toHaveCount(0);
  }
  fs.mkdirSync(shots, { recursive: true });
  for (const width of [1440, 640]) {
    await app.setViewportSize({ width, height: 800 });
    await app.screenshot({ path: path.join(shots, `peer-road-${width}.png`), animations: 'disabled' });
  }
  await app.setViewportSize({ width: 1440, height: 800 });
  await app.keyboard.press('Escape');

  // One project: the linked Mac's stages stay under it, and the other projects leave.
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await expect(board.locator('.road-lane .blname')).toHaveText(['orchard']);
  await expect(board.getByText('Plant plums')).toBeVisible();
  await expect(board.getByText('Fix tiles')).toHaveCount(0);
  await expect(board.locator('.road-macs')).toHaveCount(0);
  await expect(plum).not.toHaveAttribute('data-draggable', 'true');
  // This Mac's stage filter is not for the cards of the other Mac.
  await board.locator('.road-stop[data-stage="Harvest"]').click();
  await expect(plum).toContainText('Spring');
  await board.locator('.road-stop[data-stage="Harvest"]').click();
  const later = board.getByRole('button', { name: /^Not now \d/ });
  if ((await later.getAttribute('aria-pressed')) !== 'true') await later.click();
  await dropOnGoat();
  await app.screenshot({ path: path.join(shots, 'peer-road-one.png'), animations: 'disabled' });
  expect(writes).toEqual([]);
});

// Only SSH is a stand-in. Each core runs its own relay and projection.
test('two real Macs send their stages; an offline one keeps its last', async ({ app, core }) => {
  const peers = [new Core('peer-a'), new Core('peer-b')];
  const names = ['book', 'attic'];
  try {
    await Promise.all(peers.map((p) => p.ready()));
    const bin = `${REPO}/target/debug/nunchiro`;
    fs.writeFileSync(path.join(core.home, 'bin/ssh'), `#!/bin/sh
case "$*" in
${names.map((n, i) => `  *${n}*) export NUNCHIRO_HOME='${peers[i].home}'; me=${n} ;;`).join('\n')}
  *) exit 1 ;;
esac
test ! -f "${core.home}/offline-$me" || exit 1
case "$*" in
  *--stream*) echo $$ > "${core.home}/relay-$me.pid"; exec '${bin}' machine relay --stream ;;
  *) exec '${bin}' machine relay ;;
esac
`, { mode: 0o700 });
    const roads = peers.map((p, i) => {
      const dir = p.project(['meadow', 'cellar'][i]);
      p.shell(dir, 'Desk');
      const road = (...a: string[]) => p.cli('task', 'road', '--project', dir, '--json', ...a);
      road('stage', 'add', 'First');
      road('idea', 'add', ['Cut hay', 'Count jars'][i], 'First');
      return road;
    });
    for (const n of names) core.run(['machines', 'link', n, '--access', 'read-only']);
    await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
    const board = await openBoard(app, core);
    await expect(board.getByRole('button', { name: 'Cut hay' })).toBeVisible({ timeout: 30_000 });
    await expect(board.getByRole('button', { name: 'Count jars' })).toBeVisible({ timeout: 30_000 });
    roads[0]('idea', 'add', 'Bale hay', 'First');
    await expect(board.getByRole('button', { name: 'Bale hay' })).toBeVisible({ timeout: 30_000 });
    fs.writeFileSync(path.join(core.home, 'offline-attic'), '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay-attic.pid'), 'utf8')), 'SIGTERM');
    await expect(board.locator('.road-lane-mac[data-state="offline"]')).toContainText('On attic · offline', { timeout: 30_000 });
    await expect(board.getByRole('button', { name: 'Count jars' })).toBeVisible();
    for (const width of [1440, 640]) {
      await app.setViewportSize({ width, height: 800 });
      await app.screenshot({ path: path.join(shots, `peer-road-real-${width}.png`), animations: 'disabled' });
    }
  } finally {
    for (const n of names) try { core.run(['machines', 'unlink', n]); } catch { /* not linked */ }
    for (const p of peers) await p.stop();
  }
});
