import fs from 'node:fs';
import { createConnection, createServer } from 'node:net';
import path from 'node:path';
import { Core, expect, openWindow, ORIGIN, REPO, stripAbove, test } from './fixtures';
import { letGo, link, viewMenu } from './tree-harness';
import { handover, mates, owner, repo, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { seed } from './tree-seed';
import { seed as seedBoard } from './fixtures/board/coord';

// Only SSH is a stand-in. Both cores run their own relay, tree and window.
function connect(from: Core, to: Core, alias: string, access = 'read-only') {
  fs.writeFileSync(path.join(from.home, 'bin/ssh'), `#!/bin/sh
test ! -f '${from.home}/offline' || exit 1
export NUNCHIRO_HOME='${to.home}'
case "$*" in
  *--stream*) echo $$ > '${from.home}/relay.pid' ;;
  "-F none "*"machine relay"*) exec '${REPO}/target/debug/nunchiro' machine relay ;;
  *) exit 1 ;;
esac
exec '${REPO}/target/debug/nunchiro' machine relay --stream
`, { mode: 0o700 });
  from.run(['machines', 'link', alias, '--access', access]);
}

// Leave the real permission hook open until the owner answers it or the test closes the socket.
function permission(core: Core, id: string, command: string) {
  const socket = createConnection(path.join(core.home, 'core.sock'));
  const token = fs.readFileSync(path.join(core.home, 'core.token'), 'utf8').trim();
  const payload = { tool_name: 'Bash', tool_input: { command, description: 'Run tests on book' }, nunchiro_event_id: 'permission-1', nunchiro_hold: true };
  socket.on('connect', () => socket.write(JSON.stringify({ token, request: { op: 'hook', id, event: 'PermissionRequest', payload } }) + '\n'));
  return socket;
}

function questions(peer: Core, project: string, n: number) {
  for (let i = 1; i <= n; i++) {
    const task = owner(peer, { op: 'task', operation: 'new', project, text: `Release ${i}` }).Ok.tasks[0];
    expect(owner(peer, { op: 'task', operation: 'ask', project, id: task.id, text: `Ship build ${i}?`, accept: ['Yes', 'No'] }).Ok).toBeTruthy();
  }
}

for (const access of ['read-only', 'approval-required']) {
  test(`peer permission keeps the session card on ${access}`, async ({ app, core, browser }, info) => {
    const peer = new Core('peer');
    const other = await browser.newPage({ baseURL: ORIGIN });
    const master = createServer();
    let hook: ReturnType<typeof permission> | undefined;
    let linked = false;
    try {
      await peer.ready();
      stripAbove(core);
      const project = repo(core, 'shared');
      core.shell(project, 'Desk');
      const worker = peer.agent(project, 'BookWorker', 'never');
      // The core only holds a hook while its owner window is connected.
      await other.addInitScript((boot) => {
        localStorage.setItem('nunchiro.firstrun.started', '1');
        window.__NUNCHIRO__ = boot;
      }, peer.boot());
      await openWindow(other, {}, peer);
      hook = permission(peer, worker.id, 'npm test');
      await expect.poll(() => peer.cli('snapshot', '--json').sessions[0].pending.length).toBe(1);
      expect(peer.cli('snapshot', '--json').sessions[0].pending[0].terminal_only).not.toBe(true);
      connect(core, peer, 'book', access);
      linked = true;
      await expect.poll(() => core.cli('snapshot', '--json').sessions.find((s: { machine?: string }) => s.machine === 'book')?.pending.length).toBe(1);
      await openWindow(app);
      await app.locator('#icon-decisions').click();
      const panel = app.locator('.dw');
      const card = panel.locator('.deccard').filter({ hasText: 'npm test' });
      const tray = app.locator('#waiting-strip');
      await expect(panel.locator('.dw-count')).toHaveText('1 waiting');
      await expect(card).toHaveCount(1);
      await expect(card).toContainText('BookWorker');
      await expect(card).not.toContainText('{"command"');
      await expect(panel.locator('[data-peer-decision]')).toHaveCount(0);
      await expect(tray).toContainText('npm test');
      await expect(tray).not.toContainText('{"command"');
      await expect(tray.locator('.qopen')).toBeVisible();
      const actions = access === 'approval-required' ? 1 : 0;
      for (const act of ['allow', 'deny']) await expect(card.locator(`[data-act="${act}"]`)).toHaveCount(actions);
      for (const width of [1440, 640]) {
        await app.setViewportSize({ width, height: 800 });
        if (width === 640) await expect(app.locator('#icon-tree')).toHaveAccessibleName('Tree (folded)');
        await expect(card).toBeVisible();
        const open = tray.locator('.qopen');
        await expect.poll(() => open.evaluate(el => el.getBoundingClientRect().right - el.closest('.qcard')!.getBoundingClientRect().right)).toBeLessThanOrEqual(0);
        await app.screenshot({ path: path.join(REPO, `.scratch/shots/permission-${access}-${info.project.name}-${width}.png`), animations: 'disabled' });
      }
      if (actions) {
        // A rider needs the control socket to select the stand-in's one-shot relay.
        await new Promise<void>((resolve, reject) => master.once('error', reject).listen(path.join(core.home, 'mux/0'), resolve));
        await app.setViewportSize({ width: 1440, height: 800 });
        await app.locator(`.tab[data-tab="${worker.id}"]`).click();
        const dock = app.locator('.composer .deccard.docked');
        await expect(dock.locator('[data-act="allow"]')).toBeVisible();
        await expect(dock.locator('[data-act="deny"]')).toBeVisible();
        await app.screenshot({ path: path.join(REPO, `.scratch/shots/permission-chat-${info.project.name}-1440.png`), animations: 'disabled' });
        let result = '';
        hook.on('data', bytes => { result += bytes.toString(); });
        await dock.locator('[data-act="deny"]').click();
        await expect.poll(() => result).toContain('"behavior":"deny"');
        await expect.poll(() => peer.cli('snapshot', '--json').sessions[0].pending.length).toBe(0);
      } else {
        questions(peer, project, 2);
        seedBoard(peer, [{ id: 'review', title: 'Review the release', column: 'needs-decision' }]);
        owner(peer, { op: 'board_snapshot' });
        await expect(panel.locator('.dw-count')).toHaveText('4 waiting', { timeout: 15_000 });
        await expect(panel.locator('[data-peer-decision]')).toHaveCount(3);
        await expect(tray.locator('.qmore')).toHaveText('+3');
        for (const width of [640, 1440]) {
          await app.setViewportSize({ width, height: 800 });
          await expect(app.locator('#icon-tree')).toHaveAccessibleName(width === 640 ? 'Tree (folded)' : 'Tree');
          await expect(panel).toBeVisible();
          await app.screenshot({ path: path.join(REPO, `.scratch/shots/mixed-${info.project.name}-${width}.png`), animations: 'disabled' });
        }
        const group = app.locator('.tree .grp[data-project="shared"]');
        const badge = group.locator('.hb[data-tone="need"]');
        await expect(group).toHaveAttribute('data-urgency', 'waiting');
        await expect(badge).toHaveAttribute('data-n', '3');
        await app.locator('.mfilter').click();
        await expect(app.getByRole('menuitemradio', { name: /book/ })).toContainText('4 needs you');
        await app.screenshot({ path: path.join(REPO, `.scratch/shots/mixed-menu-${info.project.name}-1440.png`), animations: 'disabled' });
        await app.keyboard.press('Escape');
        await app.locator('#icon-board').click();
        await expect(app.locator('[data-board-asks]')).toHaveText('4 needs you');
        await app.screenshot({ path: path.join(REPO, `.scratch/shots/mixed-board-${info.project.name}-1440.png`), animations: 'disabled' });
        await app.locator('[data-board-asks]').click();
        await expect(card.locator('.dc-item')).toBeFocused();
        await badge.click();
        await expect(app.locator(`.tab[data-tab="${worker.id}"]`)).toHaveAttribute('aria-selected', 'true');
      }
    } finally {
      hook?.destroy();
      if (master.listening) master.close();
      await other.close();
      try {
        if (linked) core.run(['machines', 'unlink', 'book']);
      } finally {
        await peer.stop();
      }
    }
  });
}

test('peer waiting counts agree and a project without a waiting seat opens its first decision', async ({ app, core }, info) => {
  const peer = new Core('peer');
  let linked = false;
  try {
    await peer.ready();
    stripAbove(core);
    const project = repo(core, 'shared');
    for (const c of [core, peer]) {
      seed(c, { op: 'add', project, added: true });
      c.shell(project, c === core ? 'Desk' : 'Book');
    }
    questions(peer, project, 6);
    seedBoard(peer, Array.from({ length: 6 }, (_, i) => ({ id: `review-${i}`, title: `Review ${i + 1}`, column: 'needs-decision' })));
    owner(peer, { op: 'board_snapshot' });
    connect(core, peer, 'book');
    linked = true;
    await app.setViewportSize({ width: 1440, height: 800 });
    await openWindow(app);
    await app.locator('#icon-decisions').click();
    const panel = app.locator('.dw');
    const group = app.locator('.tree .grp[data-project="shared"]');
    const badge = group.locator('.hb[data-tone="need"]');
    const shot = (view: string) => app.screenshot({ path: path.join(REPO, `.scratch/shots/${view}-${info.project.name}-1440.png`), animations: 'disabled' });
    await expect(panel.locator('.dw-count')).toHaveText('12 waiting');
    await expect(panel.locator('[data-peer-decision="book"]')).toHaveCount(12);
    await expect(app.locator('#waiting-strip .qmore')).toHaveText('+11');
    await expect(group).toHaveAttribute('data-urgency', 'waiting');
    await expect(badge).toHaveAttribute('data-n', '6');
    await expect(badge).toHaveText('6');
    for (const icon of ['board', 'decisions']) {
      await expect(app.locator(`#icon-${icon} .rcount`)).toHaveText('9+');
      await expect(app.locator(`#icon-${icon}`)).toHaveAccessibleName(/12/);
    }
    await shot('twelve');
    await app.locator('.mfilter').click();
    await expect(app.getByRole('menuitemradio', { name: /book/ })).toContainText('12 needs you');
    await shot('menu');
    await app.keyboard.press('Escape');
    await badge.click();
    await expect(panel.locator('[data-peer-decision]').filter({ hasText: 'Ship build' }).first()).toBeFocused();
    await app.locator('#icon-board').click();
    const button = app.locator('[data-board-asks]');
    await expect(button).toHaveText('12 needs you');
    await shot('board');
    await button.click();
    await expect(panel.locator('[data-peer-decision]').first()).toBeFocused();
    const note = app.locator('#waiting-strip [data-peer-decision="book"] .note');
    for (const width of [1440, 640]) {
      await app.setViewportSize({ width, height: 800 });
      if (width === 640) await expect(app.locator('#icon-tree')).toHaveAccessibleName('Tree (folded)');
      await expect(note).toHaveText('Answer it on book');
      expect(await note.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      await app.screenshot({ path: path.join(REPO, `.scratch/shots/twelve-${info.project.name}-${width}.png`), animations: 'disabled' });
    }
    const desk = core.agent(project, 'DeskWorker', 'never');
    const hook = permission(core, desk.id, 'npm test');
    try {
      await expect(app.locator('#waiting-strip .qcard')).toContainText('DeskWorker');
      await expect(app.locator('#waiting-strip .qmore')).toHaveText('+12');
      await app.screenshot({ path: path.join(REPO, `.scratch/shots/local-first-${info.project.name}-640.png`), animations: 'disabled' });
    } finally {
      hook.destroy();
    }
  } finally {
    try {
      if (linked) core.run(['machines', 'unlink', 'book']);
    } finally {
      await peer.stop();
    }
  }
});

test('read-only peer decisions stay visible offline and refresh once on reconnect', async ({ app, core }, info) => {
  const peer = new Core('peer');
  let linked = false;
  try {
    await peer.ready();
    const project = repo(core, 'shared');
    for (const c of [core, peer]) {
      seed(c, { op: 'add', project, added: true });
      // A known checkout lets the receiver resolve the peer's opaque project key.
      c.shell(project, c === core ? 'Desk' : 'Book');
    }
    const task = owner(peer, { op: 'task', operation: 'new', project, text: 'Release' }).Ok.tasks[0];
    const ask = (text: string) => owner(peer, { op: 'task', operation: 'ask', project, id: task.id, text, accept: ['Yes', 'No'] }).Ok;
    expect(ask('Ship the build?')).toBeTruthy();
    seedBoard(peer, [{ id: 'ship', title: 'Review the release', column: 'needs-decision' }]);
    owner(peer, { op: 'board_snapshot' });
    const list = peer.cli('snapshot', '--json');
    expect(list.owner_decisions).toHaveLength(1);
    expect(list.asks).toHaveLength(1);
    // The task raises both a Board item and a projected question. Only the question should show.
    expect(list.board_decisions.map((b: { source: string }) => b.source).sort()).toEqual(['item', 'manual']);
    const read = owner(peer, { op: 'list' }).Ok;
    expect(read.owner_decisions ?? []).toHaveLength(0);
    expect(read.asks).toHaveLength(1);
    connect(core, peer, 'book');
    linked = true;
    await app.goto('/');
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await app.locator('#icon-decisions').click();
    const panel = app.locator('.dw');
    const cards = panel.locator('[data-peer-decision="book"]');
    await expect(cards).toHaveCount(2);
    await expect(panel.locator('.dw-count')).toHaveText('2 waiting');
    await expect(panel).toContainText('Ship the build?');
    await expect(panel).toContainText('Review the release');
    await expect(cards.getByText('Answer it on book')).toHaveCount(2);
    await expect(cards.locator('button, input, textarea')).toHaveCount(0);
    await expect(app.locator('#icon-decisions')).toBeVisible();
    await expect(app.locator('.tree .grp[data-project="shared"]')).toHaveCount(1);
    for (const width of [1440, 640]) {
      await app.setViewportSize({ width, height: 800 });
      await expect(panel).toBeVisible();
      await app.screenshot({ path: path.join(REPO, `.scratch/shots/peer-decisions-${info.project.name}-${width}.png`), animations: 'disabled' });
      expect(await panel.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    }
    const offline = path.join(core.home, 'offline');
    fs.writeFileSync(offline, '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay.pid'), 'utf8')), 'SIGTERM');
    await expect(panel.locator('[data-peer-decision="book"][data-offline]')).toHaveCount(2);
    await expect(cards.getByText('Not connected')).toHaveCount(2);
    expect(ask('Ship the patch?')).toBeTruthy();
    await expect(panel).toContainText('Ship the build?');
    fs.unlinkSync(offline);
    await expect(panel).toContainText('Ship the patch?', { timeout: 15_000 });
    await expect(panel).not.toContainText('Ship the build?');
    await expect(cards).toHaveCount(2);
    await expect(panel.locator('[data-offline]')).toHaveCount(0);
  } finally {
    try {
      if (linked) core.run(['machines', 'unlink', 'book']);
    } finally {
      await peer.stop();
    }
  }
});

test('read-only link shows an uploaded Lead portrait in the tree and chat', async ({ app, core, browser }) => {
  const peer = new Core('peer');
  const other = await browser.newPage({ baseURL: ORIGIN });
  const master = createServer();
  try {
    await peer.ready();
    tokenClaude(core);
    const project = repo(core, 'demo');
    mates(core, [{ id: 'bot-kestrel', name: 'Kestrel', project, lead: true }]);
    await openWindow(app, {}, core);
    await openSettings(app);
    await goPage(app, 'team');
    await app.locator('.settings [data-open-bots]').click();
    await app.locator('[data-bots] [data-bot="bot-kestrel"]').click();
    const bot = app.locator('[data-bot-page="bot-kestrel"]');
    await bot.locator('input[type="file"]').setInputFiles(path.join(REPO, 'web/tests/fixtures/fidelity-chat/attachment.png'));
    await expect(bot.locator('.bot-face-ctl img.f-img')).toBeVisible();
    await bot.locator('[data-bot-chat]').click();
    const local = app.locator('.shead .face img.f-img');
    await expect(local).toBeVisible();
    const src = await local.getAttribute('src');
    connect(peer, core, 'desk');
    await other.addInitScript((boot) => {
      localStorage.setItem('nunchiro.firstrun.started', '1');
      window.__NUNCHIRO__ = boot;
    }, peer.boot());
    // The stand-in has no OpenSSH master. The core requires a Unix socket before it permits a rider.
    peer.cli('snapshot', '--json');
    await expect.poll(() => peer.cli('machine', 'status').machines[0]?.channel?.state).toBe('up');
    await new Promise<void>((resolve, reject) => master.once('error', reject).listen(path.join(peer.home, 'mux/0'), resolve));
    await other.goto('/');
    await expect(other.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await letGo(other);
    await link(other);
    const row = other.locator('.tree .wt2[data-coordinator]');
    await expect(row).toContainText('Kestrel');
    await expect(row.locator('.face img.f-img')).toBeVisible();
    expect(await row.locator('.face img.f-img').getAttribute('src') === src).toBe(true);
    await row.click();
    const header = other.locator('.shead .face img.f-img');
    await expect(header).toBeVisible();
    expect(await header.getAttribute('src') === src).toBe(true);
  } finally {
    master.close();
    await other.close();
    await peer.stop();
  }
});

test('a peer-only project returns without reloading after an offline core restart', async ({ app, core }) => {
  const peer = new Core('peer');
  let linked = false;
  try {
    await peer.ready();
    seed(peer, { op: 'add', project: peer.project('Catalog'), added: true });
    connect(core, peer, 'book');
    linked = true;
    await app.goto('/');
    const remote = app.locator('.tree .grp[data-project="Catalog"]');
    await expect(remote).toBeVisible();
    const offline = path.join(core.home, 'offline');
    fs.writeFileSync(offline, '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay.pid'), 'utf8')), 'SIGTERM');
    await expect(remote.locator('[data-offline]')).toBeVisible();
    core.run(['serve', 'stop', '--yes']);
    await expect.poll(() => core.proc.exitCode !== null, { timeout: 10_000 }).toBe(true);
    await core.restart();
    await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
    await app.goto('/');
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await expect(remote).toHaveCount(0);
    await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Machine' }).click();
    await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Project' }).click();
    const start = Date.now();
    fs.unlinkSync(offline);
    await expect.poll(() => core.cli('machine', 'status').machines[0]?.channel?.state, { timeout: 15_000 }).toBe('up');
    const up = Date.now();
    await expect(remote).toBeVisible({ timeout: 10_000 });
    test.info().annotations.push({ type: 'reconnect', description: `Catalog returned in ${Date.now() - start} ms, ${Date.now() - up} ms after channel up` });
  } finally {
    try {
      if (linked) core.run(['machines', 'unlink', 'book']);
    } finally {
      await peer.stop();
    }
  }
});

test('All machines shows the same ordered projects and one Lead in both windows with no sessions on one Mac', async ({ app, core, browser }) => {
  const peer = new Core('peer');
  const other = await browser.newPage({ baseURL: ORIGIN });
  let linked = false;
  try {
    await peer.ready();
    const bare = peer.project('private/shop');
    seed(peer, { op: 'add', project: bare, added: true }, { op: 'project_name', project: bare, name: 'Catalog' });
    const docs = core.project('docs');
    seed(core, { op: 'add', project: docs, added: true });
    const { lead } = await handover(core, docs);
    lead('Release captain', 'haiku');
    connect(core, peer, 'book');
    linked = true;
    connect(peer, core, 'desk');
    await other.addInitScript((boot) => {
      localStorage.setItem('nunchiro.firstrun.started', '1');
      window.__NUNCHIRO__ = boot;
    }, peer.boot());
    // A sessionless project can be selected on startup, so wait for the connection, not a tab.
    await Promise.all([app.goto('/'), other.goto('/')]);
    for (const c of [core, peer]) await expect.poll(() => c.cli('machine', 'status').machines[0]?.channel?.state).toBe('up');
    for (const page of [app, other]) {
      await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
      await letGo(page);
      await link(page);
      const names = page.locator('.tree .grp[data-project] > .head .n b');
      await expect(names).toHaveText(['Catalog', 'docs']);
      const [catalogX, docsX] = await names.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().left));
      expect(Math.abs(catalogX - docsX)).toBeLessThan(1);
      const project = page.locator('.tree .grp[data-project="docs"]');
      const rows = project.locator('.wt2[data-menu-session]');
      await expect(rows).toHaveCount(1);
      await expect(rows.locator('.coord-badge')).toHaveText('Lead');
      await expect(rows.locator('.nm')).toHaveText('Release captain');
      await expect(rows.locator('.cpill')).toHaveText('2');
      await project.locator('.cpill-hit').click();
      const lineage = page.locator('[data-sec="lineage"]');
      await expect(lineage).toContainText('From Opus 5.6 · 1');
      await expect(lineage).toContainText('From Sonnet · 1');
      await expect(lineage.locator('[data-former] .lin-heading .insp-cut')).toHaveText(['From Sonnet', 'From Opus 5.6']);
      await lineage.getByRole('button', { name: 'Open chat' }).last().click();
      await expect(page.locator('.tab[aria-selected=true]')).toContainText('Opus 5.6');
    }
    expect(await app.locator('.tree').innerHTML()).not.toContain(bare);
    const remote = app.locator('.tree .grp[data-project="Catalog"]');
    await expect(remote.locator('button, [data-menu]')).toHaveCount(0);
    await app.locator('.mfilter').click();
    await app.getByRole('menuitemradio', { name: /book/ }).click();
    await expect(app.locator('.tree .grp[data-project]')).toHaveCount(1);
    await expect(remote).toBeVisible();
    await expect(other.locator('.tree .grp[data-project]')).toHaveCount(2);
    await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Machine' }).click();
    await app.reload();
    await expect(app.locator('.tree [data-machine="book"] .grp[data-project="Catalog"]')).toBeVisible();
    await expect(other.locator('.tree .grp[data-project="docs"] .coord-badge')).toBeVisible();
    await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Project' }).click();
    fs.writeFileSync(path.join(core.home, 'offline'), '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay.pid'), 'utf8')), 'SIGTERM');
    await expect(remote.locator('[data-machine-pill="book"][data-offline]')).toBeVisible();
    // A reload can meet the core's in-flight limit before the first fleet snapshot.
    let refused = false;
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      ws.onMessage((msg) => {
        const frame = typeof msg === 'string' ? JSON.parse(msg) : null;
        if (!refused && frame?.request?.op === 'machine_status' && !frame.request.label) {
          refused = true;
          return ws.send(JSON.stringify({ id: frame.id, response: { Err: 'too many requests in flight' }, refusal: { code: 'too_many_requests' } }));
        }
        server.send(msg);
      });
      server.onMessage((msg) => ws.send(msg));
    });
    await letGo(app);
    await app.reload();
    await expect(remote.locator('[data-machine-pill="book"][data-offline]')).toBeVisible();
    expect(refused).toBe(true);
    await expect(app.locator('.tree .grp[data-project]')).toHaveCount(1);
    fs.unlinkSync(path.join(core.home, 'offline'));
    await expect(remote.locator('[data-machine-pill="book"]:not([data-offline])')).toBeVisible();
    seed(peer, { op: 'group_create', name: 'Work', project: bare });
    await letGo(app);
    const group = app.locator('.tree [data-group="Work"]');
    await group.locator('.ghead .chev').click();
    await app.reload();
    await expect(group).toHaveAttribute('data-folded', 'true');
    // Now both cores have a Lead for the same checkout. Distinguish them even with different names.
    const second = peer.agent(docs, 'Proofreader', 'ask');
    owner(peer, { op: 'task', operation: 'coordinator', project: docs, text: second.id });
    fs.writeFileSync(path.join(docs, 'ask'), '');
    await other.reload();
    await expect(other.locator('.tree .grp[data-project="Catalog"]')).toBeVisible();
    const leads = other.locator('.tree .grp[data-project="docs"] [data-coordinator]');
    await expect(leads).toHaveCount(2);
    await app.locator('.mfilter').click();
    await app.getByRole('menuitemradio', { name: /All machines/ }).click();
    for (const page of [app, other]) {
      const both = page.locator('.tree .grp[data-project="docs"] [data-coordinator]');
      await expect(both.locator('.lead-needs')).toHaveText('1 needs you');
      await expect(both.locator('.mach-pill:visible')).toHaveCount(2);
    }
    fs.writeFileSync(path.join(core.home, 'offline'), '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay.pid'), 'utf8')), 'SIGTERM');
    const shared = app.locator('.tree .grp[data-project="docs"]');
    await expect(shared.locator('[data-coordinator] [data-offline]')).toBeVisible();
    await expect(shared.locator('.head [data-offline]')).toHaveCount(0);
  } finally {
    await other.close();
    try {
      if (linked) core.run(['machines', 'unlink', 'book']);
    } finally {
      await peer.stop();
    }
  }
});
