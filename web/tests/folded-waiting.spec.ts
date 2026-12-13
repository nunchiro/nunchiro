// CF2 / needs 128: what a fold keeps of a waiting session. A folded group keeps its waiting rows; a folded project shows
// its head alone, with the orange bar and wash. Answers belong to the decision card, never to the sidebar.
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test, type Core } from './fixtures';
import { asking, fakes, gitRepo, PERMISSION, proxy, show } from './decision-rows-seed';
import { seed } from './tree-seed';

const groupSeed = (core: Core, p: string) => seed(core, { op: 'group_create', name: 'Web', project: p });

for (const head of ['project', 'group'] as const) {
  test(`folded_head_keeps_the_ask_in_reach (${head})`, async ({ app, core }) => {
    fakes(core);
    const p = gitRepo(core, 'repo');
    const a = core.agent(p, 'asking', 'go', true);
    if (head === 'group') groupSeed(core, p);
    const px = await proxy(app);
    await openWindow(app);
    show(a.cwd, 'go', PERMISSION('touch out'));
    await expect(asking(app, a.id)).toBeVisible();
    await app.getByRole('button', { name: head === 'project' ? 'Collapse repo' : 'Collapse group Web', exact: true }).click();
    await app.mouse.move(1000, 600);
    await app.locator('.cbox textarea').focus();
    const bar = app.locator(`${head === 'project' ? '.grp[data-project] > .row.head' : '.pgrp .ghead'} .hbars > .hb[data-tone="need"]`);
    await expect(bar).toHaveAttribute('data-n', '1');
    await expect(asking(app, a.id)).toHaveCount(head === 'group' ? 1 : 0);
    if (head === 'project') await expect(app.locator('.grp[data-project] > .row.head')).toHaveAttribute('data-wash', 'need');
    // No line, no answer control, and the row's number keys send nothing.
    await expect(app.locator('.tree .q, .tree [data-act]')).toHaveCount(0);
    if (head === 'group') {
      await asking(app, a.id).focus();
      for (const key of ['Digit1', 'Digit3', 'Space']) await app.keyboard.press(key);
      await expect(app.locator('.peek, .dn')).toHaveCount(0);
      expect(px.sent).toEqual([]);
    }
    // The one item's bar jumps to the asking session, whose card is above its composer or listed in Decisions.
    await bar.click();
    await expect(app.locator(`.dw .deccard[data-session="${a.id}"], .composer .deccard.docked[data-session="${a.id}"]`).first()).toBeVisible();
    if (head === 'group') await expect.poll(() => fs.readFileSync(path.join(core.home, 'tree.toml'), 'utf8')).toContain('group:Web'); // the fold is saved a moment after the click
  });
}
