import fs from 'node:fs';
import path from 'node:path';
import { Core, expect, openWindow, ORIGIN, REPO, test } from './fixtures';
import { letGo, link } from './tree-harness';
import { seed } from './tree-seed';

// Only SSH is a stand-in. Both cores run their own relay, tree and window.
function connect(from: Core, to: Core, alias: string) {
  fs.writeFileSync(path.join(from.home, 'bin/ssh'), `#!/bin/sh
case "$*" in *--stream*) ;; *) exit 1 ;; esac
test ! -f '${from.home}/offline' || exit 1
echo $$ > '${from.home}/relay.pid'
export NUNCHIRO_HOME='${to.home}'
exec '${REPO}/target/debug/nunchiro' machine relay --stream
`, { mode: 0o700 });
  from.run(['machines', 'link', alias, '--access', 'read-only']);
}

test('All machines shows the same ordered projects in both windows with no sessions on one Mac', async ({ app, core, browser }) => {
  const peer = new Core('peer');
  const other = await browser.newPage({ baseURL: ORIGIN });
  let linked = false;
  try {
    await peer.ready();
    const bare = peer.project('private/shop');
    seed(peer, { op: 'add', project: bare, added: true }, { op: 'project_name', project: bare, name: 'Catalog' });
    core.shell(core.project('docs'), 'writer');
    connect(core, peer, 'book');
    linked = true;
    connect(peer, core, 'desk');
    await other.addInitScript((boot) => {
      localStorage.setItem('nunchiro.firstrun.started', '1');
      window.__NUNCHIRO__ = boot;
    }, peer.boot());
    await Promise.all([openWindow(app, {}, core), openWindow(other, {}, peer)]);
    for (const c of [core, peer]) await expect.poll(() => c.cli('machine', 'status').machines[0]?.channel?.state).toBe('up');
    for (const page of [app, other]) {
      await letGo(page);
      await link(page);
      const names = page.locator('.tree .grp[data-project] > .head .n b');
      await expect(names).toHaveText(['Catalog', 'docs']);
      const [catalog, docs] = await names.evaluateAll((els) => els.map((e) => e.getBoundingClientRect().left));
      expect(Math.abs(catalog - docs)).toBeLessThan(1);
    }
    expect(await app.locator('.tree').innerHTML()).not.toContain(bare);
    const remote = app.locator('.tree .grp[data-project="Catalog"]');
    await expect(remote.locator('button, [data-menu]')).toHaveCount(0);
    await app.locator('.mfilter').click();
    await app.getByRole('menuitemradio', { name: /book/ }).click();
    await expect(app.locator('.tree .grp[data-project]')).toHaveCount(1);
    await expect(remote).toBeVisible();
    await expect(other.locator('.tree .grp[data-project]')).toHaveCount(2);
    fs.writeFileSync(path.join(core.home, 'offline'), '');
    process.kill(Number(fs.readFileSync(path.join(core.home, 'relay.pid'), 'utf8')), 'SIGTERM');
    await expect(remote.locator('[data-machine-pill="book"][data-offline]')).toBeVisible();
  } finally {
    await other.close();
    if (linked) core.run(['machines', 'unlink', 'book']);
    await peer.stop();
  }
});
