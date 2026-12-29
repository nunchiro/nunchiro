// The command list and the hint of the message box in a narrow side chat: no name breaks inside a word, "Opens terminal" stays
// whole, no hint is cut, and nothing scrolls sideways. All languages, the three agents, light and dark.
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, REPO, test, type Core } from './fixtures';
import { TABLES } from './i18n-tables';
import { question, setup, shot } from './side-chat';

const LANGUAGES = Object.keys(TABLES);
const KINDS = { claude: {}, codex: { kind: 'codex' }, acp: { kind: 'acp', acp_agent: 'talker' } };

async function narrow(app: Page, core: Core, kind: keyof typeof KINDS = 'claude', language = 'en') {
  const at = await setup(app, core);
  if (language !== 'en') {
    // After the window is open: the helpers wait for its English words.
    await app.evaluate((l) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ language: l })), language);
    await app.reload();
    await app.locator(`.tab[data-tab="${at.main}"]`).click();
    await expect(app.locator('html')).toHaveAttribute('lang', new RegExp(`^${language.slice(0, 2)}`, 'i'));
    await expect(at.split.locator('.composer textarea')).toBeVisible();
  }
  at.st.kinds[at.side] = KINDS[kind];
  at.st.push();
  expect((await at.split.boundingBox())!.width).toBeLessThanOrEqual(320);
  return { ...at, box: at.split.locator('.composer textarea:not(.hoff-edit)') };
}

/** What is wrong with the rows of the open list. */
const rowFaults = (list: ReturnType<Page['locator']>) =>
  list.evaluate((el) => {
    const faults: string[] = [];
    if (el.scrollWidth > el.clientWidth) faults.push(`the list scrolls sideways: ${el.scrollWidth} in ${el.clientWidth}`);
    for (const row of el.querySelectorAll<HTMLElement>('[role="option"]')) {
      const walk = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
      let name = walk.nextNode();
      while (name && !name.textContent!.trim().startsWith('/')) name = walk.nextNode();
      if (!name) continue;
      const range = document.createRange();
      range.selectNodeContents(name);
      const lines = new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
      if (lines !== 1) faults.push(`${name.textContent} stands on ${lines} lines`);
      const box = row.getBoundingClientRect();
      if (range.getBoundingClientRect().right > box.right) faults.push(`${name.textContent} is cut`);
      const badge = row.querySelector<HTMLElement>('.cm-opens');
      if (badge && (badge.scrollWidth > badge.clientWidth || badge.getBoundingClientRect().right > box.right || badge.getBoundingClientRect().left < box.left)) faults.push(`the badge of ${name.textContent} is cut`);
    }
    return faults;
  });

for (const language of LANGUAGES)
  test(`side_chat_list_${language}: each command stands whole on one line in a narrow side chat`, async ({ app, core }) => {
    const { box, split } = await narrow(app, core, 'claude', language);
    await box.click();
    await app.keyboard.type('/');
    const list = split.locator('.composer-menu [role="listbox"]');
    await expect(list.getByRole('option').first()).toBeVisible();
    if (language === 'en')
      for (const colorScheme of ['light', 'dark'] as const) {
        await app.emulateMedia({ colorScheme });
        await shot(app, `list-${colorScheme}`);
      }
    expect(await rowFaults(list)).toEqual([]);
    const menu = split.locator('.composer-menu');
    expect(await menu.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  });

test('side_chat_list_codex: the commands of Codex too', async ({ app, core }) => {
  const { box, split } = await narrow(app, core, 'codex');
  await box.click();
  await app.keyboard.type('/');
  const list = split.locator('.composer-menu [role="listbox"]');
  await expect(list.getByRole('option', { name: /^\/permissions/ })).toBeAttached();
  expect(await rowFaults(list)).toEqual([]);
});

/** The hint is whole: the empty box scrolls in no direction. (No browser ends the hint of a text field with "…".) */
const hintFaults = (box: ReturnType<Page['locator']>) =>
  box.evaluate((e: HTMLTextAreaElement) => {
    return {
      sideways: Math.max(0, e.scrollWidth - e.clientWidth),
      down: Math.max(0, e.scrollHeight - e.clientHeight - 1),
      barX: getComputedStyle(e).overflowX,
    };
  });
const WHOLE = { sideways: 0, down: 0, barX: 'hidden' };

for (const language of LANGUAGES)
  test(`side_chat_hint_${language}: the hint of the empty box stays in the box, also while a question waits`, async ({ app, core }, info) => {
    const { side, st, box, split } = await narrow(app, core, 'claude', language);
    await expect(box).toHaveAttribute('placeholder', /.+/);
    expect(await hintFaults(box)).toEqual(WHOLE);
    st.items[side] = [question(side, 'q1', 'Which one?')];
    st.push();
    await expect(split.locator('.deccard.docked')).toBeVisible();
    if (language === 'en')
      for (const colorScheme of ['light', 'dark'] as const) {
        await app.emulateMedia({ colorScheme });
        await shot(app, `hint-${colorScheme}`);
      }
    await split.locator('.cbox').screenshot({ path: path.join(REPO, `.scratch/shots/side-chat-hint-cut-${language}-${info.project.name}.png`) });
    expect(await hintFaults(box)).toEqual(WHOLE);
  });

for (const kind of ['codex', 'acp'] as const)
  test(`side_chat_hint_${kind}: the hint of this agent too`, async ({ app, core }) => {
    const { box } = await narrow(app, core, kind);
    expect(await hintFaults(box)).toEqual(WHOLE);
    await shot(app, `hint-${kind}`);
  });

test('saved_drafts_keep_their_rules: a saved draft of one long word wraps in a narrow side chat', async ({ app, core }) => {
  const { box, split } = await narrow(app, core);
  await box.fill('W'.repeat(60));
  await split.getByRole('button', { name: 'Save this draft for later' }).click();
  await split.getByRole('button', { name: 'Saved drafts (1)' }).click();
  const menu = split.locator('.composer-menu');
  await expect(menu.locator('.apply')).toContainText('WWW');
  await shot(app, 'drafts');
  expect(await menu.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  const [m, x] = await Promise.all([menu, menu.locator('.discard')].map(async (l) => (await l.boundingBox())!));
  expect(x.x + x.width).toBeLessThanOrEqual(m.x + m.width);
});
