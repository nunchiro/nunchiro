// The Git rows of the Inspector show their state in the icon: a shape and a colour for a pull request, teal for a branch and
// for something to commit, green and red for changes, grey when there is nothing. The words beside the icon say it too.
import type { Locator } from '@playwright/test';
import { expect, test } from './fixtures/chat/harness';
import { inspector, seed } from './inspector-seed';

const GREY = '--muted', TEAL = '--tool-plugin', GREEN = '--light-done', RED = '--light-bad', BLUE = '--light-run', PURPLE = '--tool-mcp';
/** Whether `l` is painted in the theme's `token`. */
const paints = async (l: Locator, token: string) =>
  expect
    .poll(() =>
      l.evaluate((el, name) => {
        const probe = document.body.appendChild(document.createElement('i'));
        probe.style.color = `var(${name})`;
        const want = getComputedStyle(probe).color;
        probe.remove();
        return getComputedStyle(el).stroke === 'none' || el.matches('.oi:not(.si)') ? getComputedStyle(el).color === want : getComputedStyle(el).stroke === want;
      }, token),
    )
    .toBe(true);
const url = 'https://github.com/o/r/pull/12';
const git = (more: object, files = [{ path: 'a.ts', status: 'modified', additions: 4, deletions: 2 }]) => ({ type: 'diff', base: { kind: 'commit', sha: 'a1' }, base_missing: false, files, truncated: false, git: { branch: 'topic', head: '7445d3f1b0aa', dirty: true, upstream: true, ahead: 0, behind: 0, ...more } });

const STATES: [state: string, shape: string, token: string, word: string][] = [
  ['checks_pass', 'pr', GREEN, 'Checks pass'],
  ['checks_fail', 'pr', RED, 'Checks fail'],
  ['merged', 'merged', PURPLE, 'Merged'],
  ['draft', 'draft', GREY, 'Draft'],
  ['closed', 'closed', GREY, 'Closed'],
  // The core does not say more here: the checks may run, be absent or be unknown.
  ['open', 'pr', GREY, 'Open'],
  ['approved', 'pr', GREY, 'Approved'],
];
for (const [state, shape, token, word] of STATES)
  test(`a_pull_request_shows_its_state_${state}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('pr');
    await seed(page, { reply: (r) => (r.op === 'pr_branch' ? { type: 'pr_branch', pr: { url, number: 12, state, failed: [] } } : undefined) });
    const row = (await inspector(page, s.id)).locator('.insp-pr');
    await expect(row).toHaveAccessibleName(`#12 ${word}`);
    await expect(row.locator('svg')).toHaveAttribute('data-shape', shape);
    await paints(row.locator('svg'), token);
  });

test('each_state_of_a_pull_request_has_its_shape_and_its_colour', async () => {
  const at: string = '../src/pr/PrMark';
  const { prLook } = await import(at);
  // A state of a newer version is an open pull request whose checks are not known.
  const facts: string = '../src/board/prFacts';
  const { kindOfChip } = await import(facts);
  const { kind, checks } = kindOfChip({ state: 'a_state_of_a_newer_version', url, at: null });
  expect(prLook(kind, checks)).toEqual({ shape: 'pr', tone: `var(${GREY})` });
  expect(prLook('open', 'pending')).toEqual({ shape: 'pr', tone: `var(${BLUE})` });
  expect(prLook('open', 'pass')).toEqual({ shape: 'pr', tone: `var(${GREEN})` });
  expect(prLook('open', 'fail')).toEqual({ shape: 'pr', tone: `var(${RED})` });
  for (const unknown of ['none', null]) expect(prLook('open', unknown)).toEqual({ shape: 'pr', tone: `var(${GREY})` });
  // What is over or not ready does not take the colour of its checks.
  for (const checks of ['pass', 'fail', 'pending', 'none', null]) {
    expect(prLook('merged', checks)).toEqual({ shape: 'merged', tone: `var(${PURPLE})` });
    for (const kind of ['draft', 'closed']) expect(prLook(kind, checks)).toEqual({ shape: kind, tone: `var(${GREY})` });
  }
});

test('branch_commit_and_changes_have_their_colours', async ({ page, chatCore }) => {
  const s = chatCore.chat('git');
  await seed(page, { reply: (r) => (r.op === 'diff_list' ? git({}) : undefined) });
  const w = await inspector(page, s.id);
  const icon = (name: string | RegExp) => w.getByRole('button', { name }).locator('.insp-ico svg');
  await expect(w.getByRole('button', { name: 'Select ref' })).toHaveAccessibleDescription('topic');
  await paints(icon('Select ref'), TEAL);
  await paints(icon(/^Commit$/), TEAL);
  await paints(icon(/^Changes/).locator('path').first(), GREEN);
  await paints(icon(/^Changes/).locator('path').last(), RED);
});

test('without_a_branch_the_branch_and_commit_are_grey', async ({ page, chatCore }) => {
  const s = chatCore.chat('git');
  await seed(page, { reply: (r) => (r.op === 'diff_list' ? git({ branch: null }) : undefined) });
  const w = await inspector(page, s.id);
  await expect(w.getByRole('button', { name: 'Select ref' })).toHaveAccessibleDescription('No branch, at 7445d3f1b');
  for (const name of ['Select ref', 'Commit']) await paints(w.getByRole('button', { name, exact: true }).locator('.insp-ico svg'), GREY);
  await paints(w.getByRole('button', { name: /^Changes/ }).locator('.insp-ico path').first(), GREEN);
});

test('with_nothing_to_commit_and_no_changes_the_rows_are_grey', async ({ page, chatCore }) => {
  const s = chatCore.chat('git');
  await seed(page, { reply: (r) => (r.op === 'diff_list' ? git({ dirty: false }, []) : undefined) });
  const w = await inspector(page, s.id);
  await expect(w.getByRole('button', { name: 'Commit', exact: true })).toHaveAccessibleDescription('Nothing to commit');
  await paints(w.getByRole('button', { name: 'Commit', exact: true }).locator('.insp-ico svg'), GREY);
  const changes = w.getByRole('button', { name: /^Changes/ });
  await expect(changes.locator('.insp-ico path')).toHaveCount(2);
  for (const part of [changes.locator('.insp-ico path').first(), changes.locator('.insp-ico path').last()]) await paints(part, GREY);
  await expect(changes).toHaveText(/^Changes\s+None$/);
  await expect(changes.getByText('None')).toHaveCSS('color', await changes.locator('.insp-ico path').first().evaluate((el) => getComputedStyle(el).stroke));
});

test('an_unread_git_status_claims_nothing', async ({ page, chatCore }) => {
  const s = chatCore.chat('unread');
  let files: object[] = [];
  await seed(page, { reply: (r) => (r.op === 'diff_list' ? { ...git({}, files as never), git: null } : undefined) });
  const w = await inspector(page, s.id);
  const changes = w.getByRole('button', { name: /^Changes/ });
  const commit = w.getByRole('button', { name: 'Commit', exact: true });
  await expect.poll(() => w.getByRole('button', { name: 'Select ref' }).innerText()).not.toBe('');
  await page.waitForTimeout(300); // a word that must not come is only proven after the reply has drawn
  await expect(changes).toHaveText(/^Changes\s*$/);
  await expect(commit).toHaveText('Commit');
  await expect(commit).toHaveAccessibleDescription('');
  await expect(commit).toBeDisabled();
  // The comparison was read, so its counts stay.
  files = [{ path: 'a.ts', status: 'modified', additions: 4, deletions: 2 }];
  await inspector(page, s.id);
  await expect(changes).toHaveText(/^Changes\s+\+4−2$/);
  await expect(commit).toHaveText('Commit');
});

const GONE: [name: string, list: object, says: string][] = [
  ['missing', { base_missing: true }, 'The start commit no longer exists. Git history was rewritten or cleaned up, so there is nothing to compare.'],
  ['unknown', { base: null }, 'Start commit unknown: this session started before Nunchiro recorded it, so there is nothing to compare with.'],
];
for (const [name, list, says] of GONE)
  test(`changes_without_a_comparison_say_so_${name}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('gone');
    await seed(page, { reply: (r) => (r.op === 'diff_list' ? { ...git({ dirty: false }, []), ...list } : undefined) });
    const w = await inspector(page, s.id);
    const changes = w.getByRole('button', { name: /^Changes/ });
    await expect(changes).toHaveAccessibleName(`Changes ${says}`);
    await expect(changes).not.toContainText('None');
    expect((await changes.boundingBox())!.height, 'one line').toBeLessThanOrEqual((await w.getByRole('button', { name: 'Commit', exact: true }).boundingBox())!.height + 1);
    await changes.hover();
    await expect(page.getByRole('tooltip')).toHaveText(says);
  });

// The approved drawing: two circles on the left, a third where the shape ends, and one path.
const DRAWN: Record<string, [y: number, path: string]> = {
  branch: [5, 'M4.5 5.6v4.8M11.5 6.6c0 2.6-4 2.2-6.4 4'],
  pr: [12, 'M4.5 5.6v4.8M11.5 10.4V6.5a2 2 0 0 0-2-2H8M9.5 3 8 4.5 9.5 6'],
  draft: [12, 'M4.5 5.6v4.8M11.5 3.4v.6M11.5 7v.6'],
  merged: [8.5, 'M4.5 5.6v4.8M4.7 5.6c.6 2 2.4 2.9 5.2 2.9'],
  closed: [12, 'M4.5 5.6v4.8M11.5 10.4V8M10 2.8l3 3M13 2.8l-3 3'],
};
test('the_branch_and_the_pull_request_are_drawn_as_approved', async ({ page, chatCore }) => {
  const s = chatCore.chat('drawn');
  let state = 'open';
  await seed(page, { reply: (r) => (r.op === 'pr_branch' ? { type: 'pr_branch', pr: { url, number: 12, state, failed: [] } } : undefined) });
  const drawn = (l: Locator) => l.evaluate((el) => [el.getAttribute('viewBox'), el.getAttribute('stroke-width'), ...[...el.querySelectorAll('circle')].map((c) => ['cx', 'cy', 'r'].map((a) => Number(c.getAttribute(a))).join(' ')), ...[...el.querySelectorAll('path')].map((p) => p.getAttribute('d'))]);
  const want = ([y, path]: [number, string]) => ['0 0 16 16', '1.5', '4.5 4 1.6', '4.5 12 1.6', `11.5 ${y} 1.6`, path];
  for (const [shape, st] of [['pr', 'open'], ['draft', 'draft'], ['merged', 'merged'], ['closed', 'closed']]) {
    state = st;
    const w = await inspector(page, s.id);
    await expect(w.locator('.insp-pr svg')).toHaveAttribute('data-shape', shape);
    expect(await drawn(w.locator('.insp-pr svg')), shape).toEqual(want(DRAWN[shape]));
    expect(await drawn(w.getByRole('button', { name: 'Select ref' }).locator('.insp-ico svg')), 'branch').toEqual(want(DRAWN.branch));
  }
});
