// V2.5-8/9 (ticket 149): the PR view from the chip, the PRs tab by merge readiness, merge behind a confirm step.
// The real core runs a `gh` shim on its PATH; the shim logs every argv line, so a test sees exactly what gh was asked.
import { append, openChat, rec, test, expect } from './fixtures/chat/harness';
import { imeKeydown, tabStaysIn } from './fixtures';
import { byReadiness } from '../src/pr/readiness';
import { HEAD, item, LIST, shim, URL } from './pr-shim';

test('pr_tab_sorted_by_readiness: ready, checks pass, waiting, blocked, draft', () => {
  expect(byReadiness(LIST).map((p) => p.number)).toEqual([4, 3, 5, 6, 2, 1]);
  // Inside a tier the most recently updated comes first.
  const a = item(7, { updated_at: '2026-10-01T00:00:00Z' });
  const b = item(8, { updated_at: '2026-10-02T00:00:00Z' });
  expect(byReadiness([a, b]).map((p) => p.number)).toEqual([8, 7]);
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nunchiro.chatView.v2', 'verbose'));
});

async function chipChat(page: import('@playwright/test').Page, chatCore: import('./fixtures/chat/harness').ChatCore) {
  const runs = shim(chatCore.home);
  const s = chatCore.chat('alpha');
  append(s.file, rec.user('open a pr'), rec.use('t1', 'Bash', { command: 'gh pr create' }), rec.result('t1', URL));
  await openChat(page, s.id);
  const chip = page.locator('.shead .prchip button').first(); // ticket 1031: the chip is in the session header
  await expect(chip).toBeVisible({ timeout: 20_000 });
  return { runs, chip };
}

test('pr_view_from_chip: the chip opens the view (summary, timeline, changed code, reviewers, labels), then the PRs tab', async ({ page, chatCore }) => {
  const { runs, chip } = await chipChat(page, chatCore);
  await chip.click(); // click 1
  const dlg = page.getByRole('dialog', { name: 'Pull request' });
  // Off by default (needs 82): no gh until the owner turns it on.
  await expect(dlg.getByText('Turn on live PR status')).toBeVisible();
  expect(runs()).toEqual([]);
  await dlg.getByRole('button', { name: 'Turn on' }).click();
  await expect(dlg.getByRole('heading', { name: /Add the PR view/ })).toBeVisible();
  await expect(dlg.getByText('Body <b>not html</b>')).toBeVisible(); // outside text renders as text
  await expect(dlg.getByText('Checks pass')).toBeVisible();
  for (const s of ['Summary', 'Labels', 'Reviewers', 'Timeline', 'Changed code']) await expect(dlg.getByRole('region', { name: s })).toBeVisible();
  await expect(dlg.getByRole('region', { name: 'Labels' })).toContainText('ui');
  await expect(dlg.getByRole('region', { name: 'Reviewers' })).toContainText('amy');
  await expect(dlg.getByRole('region', { name: 'Reviewers' })).toContainText('bob requested');
  await expect(dlg.locator('.pr-timeline li')).toHaveText([/develku committed/, /amy reviewed/, /bob commented/]);
  await expect(dlg.locator('.pr-diff [data-line="add"]')).toHaveText('+added line');
  await dlg.screenshot({ path: test.info().outputPath('pr-view.png') });
  expect(runs()).toEqual([expect.stringMatching(/^pr\|view\|https:\/\/github\.com\/develku\/nunchiro\/pull\/12\|--json\|/), `pr|diff|${URL}|--color|never|`]);
  // The PRs tab (click 2 from the view): sorted by merge readiness.
  await dlg.getByRole('tab', { name: 'PRs' }).click();
  await expect(dlg.locator('.pr-row .pr-rtitle')).toHaveText(['PR 4', 'PR 3', 'PR 5', 'PR 6', 'PR 2', 'PR 1']);
  await expect(dlg.locator('.pr-row .pr-tier').first()).toHaveText('Ready to merge');
  await dlg.screenshot({ path: test.info().outputPath('pr-list.png') });
  expect(runs().at(-1)).toBe('pr|list|--repo|develku/nunchiro|--state|open|--limit|30|--json|number,title,url,isDraft,author,updatedAt,reviewDecision,mergeable,statusCheckRollup|--jq|' + runs().at(-1)!.split('--jq|')[1]);
  await page.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
});

test('merge_needs_confirm: Merge… asks first; Cancel sends nothing; Merge now merges the head commit shown', async ({ page, chatCore }) => {
  const { runs, chip } = await chipChat(page, chatCore);
  await chip.click();
  const dlg = page.getByRole('dialog', { name: 'Pull request' });
  await dlg.getByRole('button', { name: 'Turn on' }).click();
  await dlg.getByRole('combobox', { name: 'Merge method' }).selectOption('rebase');
  await dlg.getByRole('button', { name: 'Merge…' }).click();
  const ask = dlg.getByRole('alertdialog');
  await expect(ask).toContainText('Merge #12 into main (Rebase) with the GitHub CLI (gh)? Head commit: 0123456');
  await dlg.screenshot({ path: test.info().outputPath('pr-confirm.png') });
  await page.waitForTimeout(300);
  expect(runs().filter((l) => l.startsWith('pr|merge'))).toEqual([]);
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(ask).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(runs().filter((l) => l.startsWith('pr|merge'))).toEqual([]);
  await dlg.getByRole('button', { name: 'Merge…' }).click();
  await dlg.getByRole('button', { name: 'Merge now' }).click();
  await expect.poll(() => runs().filter((l) => l.startsWith('pr|merge'))).toEqual([`pr|merge|${URL}|--rebase|--match-head-commit|${HEAD}|`]);
});

test('modal_focus_pr_view: Escape closes at once, Tab stays inside, and focus goes back to the chip', async ({ page, chatCore }) => {
  const { chip } = await chipChat(page, chatCore);
  const dlg = page.getByRole('dialog', { name: 'Pull request' });
  await chip.focus();
  await page.keyboard.press('Enter');
  await expect(dlg).toBeVisible();
  await expect(dlg).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await expect(chip).toBeFocused();

  await page.keyboard.press('Enter');
  await expect(dlg.getByRole('button', { name: 'Turn on' })).toBeVisible();
  await tabStaysIn(page, dlg);
  await dlg.getByRole('button', { name: 'Close' }).click();
  await expect(chip).toBeFocused();
});

test('ime_pr_view_escape: a composing Escape, or one a control already took, keeps the view', async ({ page, chatCore }) => {
  const { chip } = await chipChat(page, chatCore);
  await chip.click();
  const dlg = page.getByRole('dialog', { name: 'Pull request' });
  await expect(dlg).toBeVisible();
  await imeKeydown(dlg, 'Escape');
  await dlg.evaluate((d) => {
    const taken = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    taken.preventDefault();
    d.dispatchEvent(taken);
  });
  await page.waitForTimeout(200);
  await expect(dlg).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
});
