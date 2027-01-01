// The face of a bot whose seat runs on a linked Mac, and of a bot whose picture cannot be shown. The rows of the linked
// Mac and its answers are stood in for on the window's socket: no test connects to another Mac.
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, REPO, test, type Core } from './fixtures';
import { mates } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { setup } from './side-chat';

const sha = (png: Buffer) => createHash('sha256').update(png).digest('hex');
const bundled = fs.readFileSync(path.join(REPO, 'web/src/bots/avatars/triage.png'));
/** A picture that this window does not carry: 256 x 256 of one colour. */
const own = (() => {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const num = (n: number) => { const b = Buffer.alloc(4); b.writeUInt32BE(n >>> 0); return b; };
    return Buffer.concat([num(data.length), body, num(zlib.crc32(body))]);
  };
  const head = Buffer.from([0, 0, 1, 0, 0, 0, 1, 0, 8, 2, 0, 0, 0]);
  const lines = Buffer.concat(Array.from({ length: 256 }, () => Buffer.concat([Buffer.from([0]), Buffer.alloc(768, 0x7a)])));
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', head), chunk('IDAT', zlib.deflateSync(lines)), chunk('IEND', Buffer.alloc(0))]);
})();

type Far = { face?: string; working?: boolean; failed?: boolean; /** More fields of the row; `machine: undefined` keeps the session on this Mac. */ row?: object; /** No bot: a session with this parent, or a parent itself. */ plain?: { parent?: string } };
type Ask = { op: string; machine?: string; request?: { op: string; id?: string; sha16?: string; stage?: string } };
/** `list`: when the list of Macs arrives. Shows the sessions in `far` (by label) as seats of bots on the Mac `mini`. Returns every request for a portrait. */
async function linked(app: Page, far: Record<string, Far>, answer: () => object = () => ({ Err: 'portrait not found' }), state = 'up', list: Promise<void> = Promise.resolve()) {
  const asked: Ask[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const { id, request: r } = JSON.parse(String(raw)) as { id: number; request?: Ask };
      const reply = (response: object) => ws.send(JSON.stringify({ id, response }));
      if (r?.op === 'machine_status') return void list.then(() => reply({ Ok: { type: 'machines', machines: [{ machine: 'mini', status: 'x', access: 'full', channel: { state } }] } }));
      if (r?.op === 'bot_face_get' || (r?.op === 'remote' && r.request?.op === 'bot_face_get')) {
        asked.push(r);
        return reply(answer());
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { event?: string; sessions?: { label: string; [k: string]: unknown }[] };
      if (msg.event !== 'snapshot') return ws.send(raw);
      for (const s of msg.sessions ?? []) {
        const f = far[s.label];
        if (f) Object.assign(s, { kind: 'claude', machine: 'mini', teammate: f.plain ? undefined : `bot-${s.label}`, ...(f.plain?.parent && { parent: f.plain.parent }), bot_face: f.face, attention: { ...(s.attention as object), working: !!f.working, working_since: f.working ? Date.now() : 0, failed: !!f.failed } }, f.row);
      }
      ws.send(JSON.stringify(msg));
    });
  });
  return asked;
}
const faceOf = (app: Page, id: string) => app.locator(`.tree button.row[data-menu-session="${id}"] .face`);
async function shows(app: Page, id: string) {
  const img = faceOf(app, id).locator('img.f-img');
  await expect(img).toBeVisible();
  await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(256);
}
/** The first letter of the name, and no drawing. */
async function initial(app: Page, id: string, letter: string, face = faceOf(app, id)) {
  await expect(face).toBeVisible();
  await expect(face.locator('svg'), 'a drawn face').toHaveCount(0);
  await expect(face.locator('.f-letter')).toHaveText(letter);
}
const seats = (core: Core, ...labels: string[]) => {
  const project = core.project('demo');
  return labels.map((label) => core.shell(project, label).id);
};

test('linked_face_bundled: a portrait that this window carries needs no request', async ({ app, core }) => {
  const [id] = seats(core, 'farbot');
  const asked = await linked(app, { farbot: { face: sha(bundled) } });
  await openWindow(app);
  await shows(app, id!);
  expect(asked).toEqual([]);
});

test('linked_face_own: a picture of the user comes over the link once and is checked', async ({ app, core }) => {
  const [a, b] = seats(core, 'farbot', 'other');
  const asked = await linked(app, { farbot: { face: sha(own) }, other: { face: sha(own) } }, () => ({ Ok: { type: 'bot_face_png', png_b64: own.toString('base64') } }));
  await openWindow(app);
  await shows(app, a!);
  await shows(app, b!);
  expect(asked).toHaveLength(1);
  expect(asked[0]).toMatchObject({ op: 'remote', machine: 'mini', request: { op: 'bot_face_get', sha16: sha(own).slice(0, 16) } });
  expect(asked[0]!.request!.stage).toBeUndefined();
});

test('linked_face_older_mac: a Mac that names no portrait gets the initial', async ({ app, core }) => {
  const [rest, work] = seats(core, 'farbot', 'other');
  const asked = await linked(app, { farbot: {}, other: { working: true } });
  await openWindow(app);
  await initial(app, rest!, 'F');
  await initial(app, work!, 'O');
  // In the tree the row says the state, not the face.
  await expect(app.locator(`.tree button.row[data-menu-session="${work}"]`), 'the sign of a working bot').toHaveAttribute('data-mark', 'work');
  await expect(app.locator(`.tree button.row[data-menu-session="${rest}"]`)).not.toHaveAttribute('data-mark', 'work');
  expect(asked).toEqual([]);
});

for (const [what, answer] of [
  ['refused', () => ({ Err: 'portrait not found' })],
  ['another picture', () => ({ Ok: { type: 'bot_face_png', png_b64: bundled.toString('base64') } })],
  ['no picture', () => ({ Ok: { type: 'bot_face_png', png_b64: '"><svg onload=x>' } })],
] as const)
  test(`linked_face_fails: ${what} gives the initial`, async ({ app, core }) => {
    const [id] = seats(core, 'farbot');
    const asked = await linked(app, { farbot: { face: sha(own) } }, answer);
    await openWindow(app);
    await expect.poll(() => asked.length, 'the window never asked for the portrait').toBeGreaterThan(0);
    await initial(app, id!, 'F');
    await expect(faceOf(app, id!).locator('img')).toHaveCount(0);
  });

test('linked_face_offline: a Mac that is away is not asked', async ({ app, core }) => {
  const [id] = seats(core, 'farbot');
  const asked = await linked(app, { farbot: { face: sha(own) } }, undefined, 'down');
  await openWindow(app);
  await initial(app, id!, 'F');
  expect(asked).toEqual([]);
});

test('linked_plain_lead: a session of another Mac that leads others and is no bot keeps the face of a Lead', async ({ app, core }) => {
  const [lead, kid] = seats(core, 'far lead', 'far kid');
  expect(kid).toBeTruthy();
  await linked(app, { 'far lead': { plain: {} }, 'far kid': { plain: { parent: lead } } });
  await openWindow(app);
  await expect(faceOf(app, lead!).locator('svg').first()).toBeVisible();
  await expect(faceOf(app, lead!).locator('.f-letter')).toHaveCount(0);
});

test('linked_face_before_the_list: no Mac is asked before the list of Macs is there, then once', async ({ app, core }) => {
  const [id] = seats(core, 'farbot');
  let arrive = () => {};
  const list = new Promise<void>((done) => (arrive = done));
  const asked = await linked(app, { farbot: { face: sha(own) } }, () => ({ Ok: { type: 'bot_face_png', png_b64: own.toString('base64') } }), 'up', list);
  await openWindow(app);
  await initial(app, id!, 'F');
  await app.waitForTimeout(1000); // a request would go out in this time
  expect(asked).toEqual([]);
  arrive();
  await shows(app, id!);
  expect(asked).toHaveLength(1);
});

test('linked_face_same_id: a bot of another Mac with the id of a bot here never shows the portrait of the one here', async ({ app, core }) => {
  mates(core, [{ id: 'bot-farbot', name: 'Ori', lead: true }]);
  const dir = path.join(core.home, 'team', 'bot-farbot');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'face.png'), own);
  fs.writeFileSync(path.join(dir, 'face.json'), JSON.stringify({ kind: 'image', v: 1, sha256: sha(own), source: 'upload', at: 1 }));
  const [id] = seats(core, 'farbot');
  await linked(app, { farbot: {} }, () => ({ Ok: { type: 'bot_face_png', png_b64: own.toString('base64') } })); // the bot here has its picture
  await openWindow(app);
  const row = app.locator('.tree').getByRole('button', { name: /^farbot,/ });
  await initial(app, id!, 'F', row.locator('.face'));
  await row.click();
  await expect(app.locator('.shead b').first()).toHaveText('farbot');
  await app.waitForTimeout(1000); // a portrait would load in this time
  await initial(app, id!, 'F', app.locator('.shead .face'));
  await expect(app.locator('.shead .lead-tag'), 'the role of the bot here').toHaveCount(0);
  await expect(row.locator('.face img')).toHaveCount(0);
  // The bot here has no session: its own row keeps its own picture.
  await expect(app.locator('.home-mate[data-mate="bot-farbot"] .face img')).toBeVisible();
  await expect(app.locator('.home-mate[data-mate="bot-farbot"] .face img')).toHaveCSS('border-width', '0px');
});

for (const failed of [false, true])
  test(`linked_same_id_home_row: a ${failed ? 'failed' : 'running'} bot of another Mac in the same Home folder has its own row, and the bot here keeps its own`, async ({ app, core }) => {
    mates(core, [{ id: 'bot-farbot', name: 'Ori', lead: true }]);
    const dir = path.join(core.home, 'team', 'home');
    fs.mkdirSync(dir, { recursive: true });
    const id = core.shell(fs.realpathSync(dir), 'farbot').id;
    await linked(app, { farbot: { failed } });
    await openWindow(app);
    const home = app.locator('.tree [data-home]');
    await expect(home.getByRole('button', { name: /^farbot,/ })).toHaveAttribute('data-menu-session', id);
    const here = home.locator('.home-mate[data-mate="bot-farbot"] button.row').first();
    await expect(here).toContainText('Ori');
    await expect(here, 'the session of the other Mac').not.toHaveAttribute('data-menu-session', id);
  });

test('linked_same_id_header: the header of a bot of another Mac offers nothing that acts on the bot here', async ({ app, core }) => {
  mates(core, [{ id: 'bot-farbot', name: 'Ori' }]);
  const [id] = seats(core, 'farbot');
  await linked(app, { farbot: { row: { level: 'standard' } } });
  await openWindow(app);
  await app.locator('.tree').getByRole('button', { name: /^farbot,/ }).click();
  await expect(app.locator(`.tab[data-tab="${id}"]`)).toBeVisible();
  await expect(app.locator('.shead b').first()).toHaveText('farbot');
  await expect(app.locator('.shead .fresh-seat'), 'New conversation').toHaveCount(0);
  await expect(app.locator('.shead .lvl-chip'), 'the level of the bot here').toHaveCount(0);
});

test('linked_same_id_tabs: the tab of an ended bot of another Mac stays while the bot here runs', async ({ app, core }) => {
  mates(core, [{ id: 'bot-farbot', name: 'Ori' }]);
  const [far, here] = seats(core, 'farbot', 'near');
  const rows: Record<string, Far> = { farbot: {}, near: { row: { machine: undefined, teammate: 'bot-farbot' } } };
  await linked(app, rows);
  await openWindow(app);
  for (const id of [far, here]) await app.locator(`.tree button.row[data-menu-session="${id}"]`).first().click();
  await expect(app.locator(`.tab[data-tab="${here}"]`)).toBeVisible();
  await expect(app.locator(`.tab[data-tab="${far}"]`)).toBeVisible();
  // Its bot ends on the other Mac; a new session brings the snapshot that says so.
  rows.farbot = { row: { state: 'resumable' } };
  core.shell(core.project('demo'), 'later');
  await expect(app.locator('.tree').getByRole('button', { name: /^farbot, resumable/ })).toBeVisible();
  await app.waitForTimeout(500); // the window would close the tab in this time
  await expect(app.locator(`.tab[data-tab="${far}"]`)).toBeVisible();
});

test('linked_face_in_the_session_list: the "#" list shows no portrait of the bot here for a bot of another Mac', async ({ app, core }) => {
  mates(core, [{ id: 'bot-farbot', name: 'Ori' }]);
  const dir = path.join(core.home, 'team', 'bot-farbot');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'face.png'), own);
  fs.writeFileSync(path.join(dir, 'face.json'), JSON.stringify({ kind: 'image', v: 1, sha256: sha(own), source: 'upload', at: 1 }));
  const far = core.agent(core.project('agents'), 'farbot', 'never-created').id;
  const { st, sview } = await setup(app, core, 1280);
  st.kinds = { [far]: { machine: 'mini', teammate: 'bot-farbot' } };
  st.push();
  const box = sview.locator('.composer textarea:not(.hoff-edit)');
  await box.click();
  await box.pressSequentially('#far');
  const row = sview.locator('.composer-menu').getByRole('option', { name: /farbot/ });
  await expect(row).toBeVisible();
  await app.waitForTimeout(1000); // a portrait would load in this time
  await initial(app, far, 'F', row.locator('.face'));
});

/** The portrait that the row of the other Mac names, with that row's name and state. The bot here with the same id has `own`. */
async function ownFace(face: Locator, eyes: string) {
  const img = face.locator('img.f-img');
  await expect(img).toBeVisible();
  await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(256);
  await expect(img, 'the picture of the bot here').not.toHaveAttribute('src', `data:image/png;base64,${own.toString('base64')}`);
  await expect(img).toHaveAttribute('alt', /^farbot, /);
  await expect(face).toHaveAttribute('data-eyes', eyes);
}
/** A Lead here with the id of the bot on the other Mac, and a picture of its own. */
function sameIdHere(core: Core) {
  mates(core, [{ id: 'bot-farbot', name: 'Ori', lead: true }]);
  const dir = path.join(core.home, 'team', 'bot-farbot');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'face.png'), own);
  fs.writeFileSync(path.join(dir, 'face.json'), JSON.stringify({ kind: 'image', v: 1, sha256: sha(own), source: 'upload', at: 1 }));
}
const busy = { waiting: false, failed: false, working: true, stale: false, working_since: 1 };

for (const [state, eyes, attention] of [['works', 'work', busy], ['waits for you', 'look', { ...busy, working: false, waiting: true }]] as const)
  test(`far_face_header: the chat header shows the portrait of a bot of another Mac that ${state}`, async ({ app, core }) => {
    sameIdHere(core);
    seats(core, 'farbot');
    await linked(app, { farbot: { face: sha(bundled), row: { attention } } });
    await openWindow(app);
    await app.locator('.tree').getByRole('button', { name: /^farbot,/ }).click();
    await expect(app.locator('.shead b').first()).toHaveText('farbot');
    await ownFace(app.locator('.shead .face'), eyes);
    await expect(app.locator('.shead .lead-tag'), 'the role of the bot here').toHaveCount(0);
  });

test('far_face_inspector: the Inspector shows the portrait of a bot of another Mac', async ({ app, core }) => {
  sameIdHere(core);
  seats(core, 'farbot');
  await linked(app, { farbot: { face: sha(bundled), working: true } });
  await openWindow(app);
  await app.locator('.tree').getByRole('button', { name: /^farbot,/ }).click();
  await expect(app.locator('.shead b').first()).toHaveText('farbot');
  await app.getByRole('button', { name: 'Open command palette' }).click();
  await app.getByRole('combobox', { name: 'Command palette search' }).fill('Open Inspector');
  await app.getByRole('option', { name: /Open Inspector/ }).first().click();
  const target = app.locator('.sbar[data-widget="inspector"] .insp-target');
  await expect(target.locator('[data-insp-target] b')).toHaveText('farbot');
  await ownFace(target.locator('.face'), 'work');
});

test('far_face_session_list: the "#" list shows the portrait of a bot of another Mac', async ({ app, core }) => {
  sameIdHere(core);
  const far = core.agent(core.project('agents'), 'farbot', 'never-created').id;
  const { st, sview } = await setup(app, core, 1280);
  st.kinds = { [far]: { machine: 'mini', teammate: 'bot-farbot', bot_face: sha(bundled), attention: busy } };
  st.push();
  const box = sview.locator('.composer textarea:not(.hoff-edit)');
  await box.click();
  await box.pressSequentially('#far');
  await ownFace(sview.locator('.composer-menu').getByRole('option', { name: /farbot/ }).locator('.face'), 'work');
});

test('linked_face_after_another: the picture of the bot before never stands for the next one, not even at the first drawing', async ({ app, core }) => {
  const { main, st } = await setup(app, core, 1280);
  st.kinds = { [main]: { machine: 'mini', teammate: 'bot-ori', bot_face: sha(bundled) } };
  st.push();
  const face = faceOf(app, main);
  await expect(face.locator('img')).toBeVisible();
  // Each state of the page under the next name: whether it has a picture.
  const drawn = await app.evaluateHandle((id) => {
    const seen: boolean[] = [];
    new MutationObserver(() => {
      const row = document.querySelector(`.tree button.row[data-menu-session="${id}"]`);
      if (row?.textContent?.includes('moved')) seen.push(!!row.querySelector('.face img'));
    }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
    return seen;
  }, main);
  st.kinds = { [main]: { machine: 'mini', teammate: 'bot-ori', label: 'moved', bot_face: 'ab'.repeat(32) } };
  st.push();
  await expect(face.locator('.f-letter')).toHaveText('M');
  const seen = await drawn.jsonValue();
  expect(seen.length).toBeGreaterThan(0);
  expect(seen, 'the picture of the bot before').not.toContain(true);
});

test('broken_face_here: a broken picture of a bot on this Mac gives the initial', async ({ app, core }) => {
  mates(core, [{ id: 'bot-ori', name: 'Ori' }]);
  const dir = path.join(core.home, 'team', 'bot-ori');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'face.png'), own.subarray(0, 60));
  fs.writeFileSync(path.join(dir, 'face.json'), JSON.stringify({ kind: 'image', v: 1, sha256: sha(own), source: 'upload', at: 1 }));
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await app.locator('[data-bots] [data-bot="bot-ori"]').click();
  const face = app.locator('[data-bot-page="bot-ori"] .bot-face-ctl .face');
  await expect(face).toBeVisible();
  await expect(face.locator('svg'), 'a drawn face').toHaveCount(0);
  await expect(face.locator('.f-letter')).toHaveText('O');
});
