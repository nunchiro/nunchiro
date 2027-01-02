import fs from 'node:fs';
import { createServer } from 'node:net';
import path from 'node:path';
import { Core, expect, openWindow, ORIGIN, REPO, test } from './fixtures';
import { letGo, link, viewMenu } from './tree-harness';
import { handover, mates, owner, repo, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { seed } from './tree-seed';

// Only SSH is a stand-in. Both cores run their own relay, tree and window.
function connect(from: Core, to: Core, alias: string) {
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
  from.run(['machines', 'link', alias, '--access', 'read-only']);
}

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
