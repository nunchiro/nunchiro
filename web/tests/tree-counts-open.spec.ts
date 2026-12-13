// needs 171 (tree rows 2-3): the counts open what they count. "+N" is a button that shows its rows in place; the
// head's colours open what they count (ticket 388 moved this from the pills to the colour strip). Neither answers, allows or denies anything.
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { seed } from './tree-seed';

const arrive = (dir: string, trigger: string) => fs.writeFileSync(path.join(dir, trigger), '');
const grpOf = (app: Page, name: string) => app.locator(`.grp[data-project="${name}"]`);

// A folded group keeps a budget of two waiting rows and counts the rest; an open project lists every row, so it has none.
const waiting = (l: Locator) => l.locator('button.row.wt2[data-mark="need"]');

test('more_button_under_a_folded_group_expands_too: "+N waiting" is a button that shows the other rows', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const tags = ['a', 'b', 'c', 'd', 'e'];
  tags.forEach((t) => core.agent(p, `agent-${t}`, `go-${t}`));
  seed(core, { op: 'group_create', name: 'Web', project: p }, { op: 'fold', key: 'group:Web', folded: true });
  await openWindow(app);
  for (const t of tags) arrive(p, `go-${t}`);
  const body = app.locator('.pgrp[data-group="Web"] .gbody');
  await expect(waiting(body)).toHaveCount(2, { timeout: 10_000 });
  await app.mouse.move(900, 600);
  const more = body.locator('.more');
  await expect(more).toHaveText('+3 waiting');
  await expect(more).toHaveJSProperty('tagName', 'BUTTON');
  await more.click();
  await expect(waiting(body)).toHaveCount(5);
  await expect(more).toHaveText('Show fewer');
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await more.click();
  await expect(waiting(body)).toHaveCount(2);
});

// ---- the strip colours. A failed session is patched in on the window's socket (the core cannot fail a shell on demand).
async function failShell(app: Page, label: string) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      for (const s of msg.sessions ?? []) if (s.label === label) Object.assign(s.attention, { failed: true, working: false });
      ws.send(JSON.stringify(msg));
    });
  });
}

test('strip_colours_open_longest_waiting: the orange bar lists the waiting sessions longest first, the red one opens the failed one; neither folds the head', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const ask = ['a', 'b'].map((t) => core.agent(p, `agent-${t}`, `go-${t}`).id);
  const broken = core.shell(p, 'broken').id;
  await failShell(app, 'broken');
  await openWindow(app);
  arrive(p, 'go-a');
  const grp = grpOf(app, 'nunchiro');
  await expect(waiting(grp)).toHaveCount(1, { timeout: 10_000 });
  await new Promise((r) => setTimeout(r, 400));
  arrive(p, 'go-b');
  const you = grp.locator('.head .hbars > .hb[data-tone="need"]');
  const bad = grp.locator('.head .hbars > .hb[data-tone="fail"]');
  const first = app.getByRole('dialog', { name: /needs you/i }).locator('.hpop-row').first();
  const press = first.getByRole('button').first(); // the row's own button; a Lead's count is another
  await expect(you).toHaveAttribute('data-n', '2');
  await expect(you).toHaveAccessibleName('Needs you: 2');
  await expect(bad).toHaveAccessibleName('Failed: 1');
  const chev = grp.getByRole('button', { name: 'Collapse nunchiro', exact: true });
  await expect(chev).toHaveAttribute('aria-expanded', 'true');

  await you.click();
  await first.click();
  await expect(app.locator(`.tab[data-tab="${ask[0]}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(chev).toHaveAttribute('aria-expanded', 'true');

  await bad.click();
  await expect(app.locator(`.tab[data-tab="${broken}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(chev).toHaveAttribute('aria-expanded', 'true');

  // Keyboard: Enter on a bar does the same as a click; the list takes focus, longest waiting first.
  await you.focus();
  await app.keyboard.press('Enter');
  await expect(press).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(app.locator(`.tab[data-tab="${ask[0]}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(grp.locator('.head .r')).toHaveAttribute('role', 'group');

  // No button inside a button on the head.
  const axe = await new AxeBuilder({ page: app }).include('.grp[data-project="nunchiro"] .head').analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  expect(await grp.locator('.head button button').count()).toBe(0);
});

test('strip_colour_answers_nothing: opening a session from a head bar sends no answer', async ({ app, core }) => {
  const p = core.project('nunchiro');
  core.agent(p, 'agent-a', 'go-a');
  const sent: string[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => typeof f.payload === 'string' && /"op":"answer"/.test(f.payload) && sent.push(f.payload)));
  await openWindow(app);
  arrive(p, 'go-a');
  const grp = grpOf(app, 'nunchiro');
  await expect(waiting(grp)).toHaveCount(1, { timeout: 10_000 });
  await grp.locator('.head .hbars > .hb[data-tone="need"]').click(); // one waiting: it opens at once
  await new Promise((r) => setTimeout(r, 300));
  expect(sent).toEqual([]);
});
