// Ticket 1115 step 1: the tree shows the lead, not its workers. A running lead's worker seats are its children: the lead
// row carries a `· N` pill and its ring, the View toggle lists them one step in; an ended one has no row; a session the
// owner closed leaves at once; the owner's own sessions stay.
import path from 'node:path';
import type { Locator } from '@playwright/test';
import { expect, openWindow, REPO, test } from './fixtures';
import { leadWorkers } from '../src/tree';
import type { Team } from '../src/lead/lead';
import type { Session } from '../src/types';
import { mates, openSeat, repo, tokenClaude, tokenOf, worker } from './leader-990';
import { patchSnapshots } from './tree-mock-states';

const SHOTS = path.join(REPO, '.scratch/shots');

const P = '/p';
const TEAM: Team = { home: '/home', teammates: [{ id: 'm-lead', name: 'Lead', job: '', kind: 'claude', project: P, lead: true }] };
let n = 0;
const session = (over: Partial<Session> = {}): Session =>
  ({ id: `s${++n}`, kind: 'claude', project: P, cwd: P, label: '', state: 'running', agent_version: null, untested: false, pid: 1, pending: [], attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 }, ...over }) as Session;

test('lead_workers_pure: seats of a running lead are workers; the owner\'s own sessions and a lead that is not running have none', () => {
  const lead = session({ teammate: 'm-lead' });
  const builder = session({ parent: lead.id, label: 'Builder · one' });
  const grandchild = session({ parent: builder.id });
  const mine = session({ label: 'mine' });
  const elsewhere = session({ parent: lead.id, project: '/q', cwd: '/q' });
  expect([...leadWorkers([lead, builder, grandchild, mine, elsewhere], TEAM)]).toEqual([builder.id, grandchild.id]);
  expect(leadWorkers([{ ...lead, state: 'resumable' }, builder], TEAM).size, 'no running lead: nothing folds').toBe(0);
});

test('workers_fold_under_lead: a Lead row with a `· N` pill, workers only under the toggle, an ended worker gone, a closed session leaves, the owner\'s rows stay', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  const mine = core.wtShell(project, 'my own shell');
  const closing = core.wtShell(project, 'close me');
  const set = await patchSnapshots(app);
  await openWindow(app, {}, core);
  const lead = await openSeat(app, core, 'Main');
  const token = await tokenOf(core, lead);
  const ids: Record<string, string> = {};
  for (const label of ['Builder · asks', 'Builder · one', 'Builder · two', 'Builder · done', 'Reviewer · one']) ids[label] = (await worker(core, token, project, label)).id;
  const base = { 'Builder · one': { working: true }, 'Builder · two': { working: true }, 'Builder · done': { exited: true }, 'Reviewer · one': { working: true }, 'my own shell': { working: true } };
  set({ ...base, 'Builder · asks': { waiting: true } });
  const width = (px: number) => app.locator('.sbar.l').evaluate((e, w) => void ((e as HTMLElement).style.width = `${w}px`), px);
  const shot = (name: string) => app.locator('.sbar.l').screenshot({ path: path.join(SHOTS, `1115-step1-${name}.png`) });
  /** Shown whole: not cut by the row's width (a word clamp or an ellipsis cuts by narrowing the box below its text). */
  const whole = (l: Locator) =>
    l.evaluate((e) => {
      // The text's own width against its box, and the box inside its parent's (the name's clamp breaks inside a word and
      // its parent clips, so scrollWidth alone reads "whole" for "M…").
      const c = document.createElement('canvas').getContext('2d')!;
      const cs = getComputedStyle(e);
      c.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
      const box = e.getBoundingClientRect();
      const up = e.parentElement!.getBoundingClientRect();
      return box.width > 0 && c.measureText(e.textContent ?? '').width <= e.clientWidth + 0.5 && box.right <= up.right + 0.5;
    });
  /** The tree takes snapshots only while neither the pointer nor focus is in it. */
  const away = async () => (await app.mouse.move(900, 600), await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur()));
  await width(300);
  await away();
  const grp = app.locator('.tree .grp[data-project="nunchiro"]');
  const row = (id: string) => grp.locator(`button.row.wt2[data-menu-session="${id}"]`);
  const leadRow = row(lead);
  const pill = leadRow.locator('.cpill');
  await expect(leadRow).toBeVisible();
  // Two levels: the lead is a Lead row (face, ring, `· N` pill); its running workers have no row of their own by default.
  // The pill counts every running worker (the one that asks, the two at work, the Reviewer), not the ended one, and takes
  // the ask's orange; the ring shows the ask too.
  await expect(leadRow).toHaveAttribute('data-lead', '');
  await expect(pill).toHaveText('· 4');
  await expect(pill).toHaveAttribute('data-tone', 'need');
  await expect(leadRow.locator('.lface')).toHaveAttribute('data-ring', 'need');
  for (const l of ['Builder · asks', 'Builder · one', 'Builder · two', 'Builder · done', 'Reviewer · one']) await expect(row(ids[l])).toHaveCount(0);
  // The head counts the one ask once, hidden or not.
  await expect(grp.locator('.row.head .r')).toHaveAttribute('aria-label', /\b1 waiting\b/);
  await expect(grp.locator('.row.head .hbars > .hb[data-tone="need"]')).toHaveAttribute('data-n', '1');
  await shot('after');
  // At the default width (250 px) the lead's name and its pill are whole.
  await width(250);
  expect(await whole(leadRow.locator('.nm')), 'lead name at 250 px').toBe(true);
  expect(await whole(pill), 'pill at 250 px').toBe(true);
  await shot('after-250');
  await width(300);
  // The View menu's toggle lists the running workers one step in, the one that asks first; the ended one stays out.
  await app.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menu', { name: 'View options' }).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' }).click();
  await away();
  const kids = grp.locator(`.l2[data-owner="${lead}"] button.row.wt2`);
  await expect(kids).toHaveCount(4);
  await expect(kids.first()).toHaveAttribute('data-menu-session', ids['Builder · asks']);
  await expect(kids.first()).toHaveAttribute('data-mark', 'need');
  await expect(grp.locator(`.l2 [data-menu-session="${ids['Builder · done']}"]`)).toHaveCount(0);
  await expect(grp.locator('.row.wt2.just')).toHaveCount(0);
  await shot('after-open');
  // The owner's own session keeps its Level 1 row, outside the Lead's block.
  await expect(row(mine.id)).toBeVisible();
  await expect(grp.locator(`.l2 [data-menu-session="${mine.id}"]`)).toHaveCount(0);

  // Nothing waits now and the Reviewer failed: the pill turns red, the failed Reviewer leads Level 2.
  set({ ...base, 'Reviewer · one': { failed: true } });
  await away();
  await expect(pill).toHaveAttribute('data-tone', 'fail');
  await expect(kids.first()).toHaveAttribute('data-menu-session', ids['Reviewer · one']);
  await expect(kids.first()).toHaveAttribute('data-mark', 'fail');
  await width(250);
  expect(await whole(leadRow.locator('.nm')), 'lead name at 250 px, red pill').toBe(true);
  await shot('after-250-nopill');
  await width(300);

  // A session the owner closes from its own row's menu leaves the tree at once: focus stays in the tree, which holds its
  // rows still meanwhile, and no dimmed "just finished" row stays for 10 minutes.
  await expect(row(closing.id)).toBeVisible();
  await row(closing.id).click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Close session' }).click();
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === closing.id)?.state).toBe('closed');
  await expect(row(closing.id)).toHaveCount(0);
  await expect(grp.locator('.row.wt2.just')).toHaveCount(0);
});
