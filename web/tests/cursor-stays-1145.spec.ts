// The cursor stays in the box where the user put it. A chat that comes to the front takes the cursor from what opened it (a tab, a
// tree row; composer-focus-1145.spec.ts), not from the box of a side chat or a pinned one. Real core, fake agents.
import fs from 'node:fs';
import type { Page } from '@playwright/test';
import { layoutFile } from './d5b';
import { expect, test, type Core } from './fixtures';
import { setup } from './side-chat';

const FRONT = '.composer:not([data-pinned]) textarea:not(.hoff-edit)';
const boxOf = (app: Page, id: string) => app.locator(`.composer[data-pinned] textarea[data-draft-for="${id}"]`);

test('cursor_after_a_tab_click: words typed into the side box right after a click on a tab stay there', async ({ app, core }) => {
  const other = core.agent(core.project('agents'), 'other', 'never-created').id;
  const { main, side, st } = await setup(app, core);
  await app.locator(`.tab[data-tab="${other}"]`).click();
  await expect(boxOf(app, side)).toHaveCount(0);
  // The side box takes the cursor as soon as it is there, before the window draws again: a busy window takes two quick
  // clicks like this. It is not there yet when the click returns, so an observer waits for it.
  await app.evaluate(
    ([main, side]) =>
      new Promise<void>((done) => {
        new MutationObserver((_, seen) => {
          const box = document.querySelector<HTMLElement>(`.composer[data-pinned] textarea[data-draft-for="${side}"]`);
          if (!box) return;
          seen.disconnect();
          box.focus();
          requestAnimationFrame(() => requestAnimationFrame(() => done()));
        }).observe(document.body, { subtree: true, childList: true, attributes: true });
        document.querySelector<HTMLElement>(`.tab[data-tab="${main}"]`)!.click();
      }),
    [main, side],
  );
  await app.keyboard.type('for the side chat');
  await expect(boxOf(app, side)).toHaveValue('for the side chat');
  await expect(app.locator(FRONT)).toHaveValue('');
  await app.keyboard.press('Enter');
  await expect.poll(() => st.sent.map((s) => s.id)).toEqual([side]);
});

/** The layout with the message box of `id` pinned in a zone of its own. */
function pin(core: Core, id: string) {
  const zone = (name: string, widget: string) => `\n[[root.children]]\nid = "${name}"\nwidgets = ["${widget}"]\n`;
  fs.writeFileSync(layoutFile(core), `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${zone('terminal', 'terminal')}${zone('composer', 'composer')}${zone('pinned-composer', `composer@${id}`)}`);
}
for (const where of ['side', 'pinned'] as const)
  test(`cursor_in_the_${where}_box: the main chat goes on under a new id, and the next words and Enter stay in this box`, async ({ app, core }) => {
    const worker = core.agent(core.project('agents'), 'worker', 'never-created').id;
    if (where === 'pinned') pin(core, worker);
    const { main, side, st } = await setup(app, core);
    const mine = where === 'side' ? side : worker;
    await boxOf(app, mine).click();
    await app.keyboard.type('first, ');
    // As after a resume or a model change: the core lists the chat under a new id that names the old one.
    const next = `${main}-2`;
    st.kinds[main] = { id: next, resumed_from: [main] };
    st.push();
    await expect(app.locator(`.tab[data-tab="${next}"]`)).toHaveAttribute('aria-selected', 'true');
    await app.waitForTimeout(200); // past the frame that a chat waits before it takes the cursor
    await app.keyboard.type('second');
    await expect(boxOf(app, mine)).toHaveValue('first, second');
    await expect(app.locator(FRONT)).toHaveValue('');
    await app.keyboard.press('Enter');
    await expect.poll(() => st.sent.map((s) => s.id)).toEqual([mine]);
  });
