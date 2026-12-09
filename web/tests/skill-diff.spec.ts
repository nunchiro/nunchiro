// End-to-end window tests for SkillDiffCard in Decisions (propose, approve, reject, undo, revert & outside banners).
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { icon, sidebar } from './d5b';

const sampleSkill = (name: string, desc: string, body: string) =>
  `---\nname: ${name}\ndescription: ${desc}\n---\n${body}\n`;

test.beforeEach(({ core }) => stripOnTop(core));

test('skill_diff_card_approve_writes_live_skill_and_undo_removes_it', async ({ app, core }) => {
  const proposed = sampleSkill('review', 'Review diffs carefully.', 'Always verify edge cases.');
  const draftPath = path.join(core.home, 'draft-review.md');
  fs.writeFileSync(draftPath, proposed, 'utf8');

  const out = core.run(['skill', 'propose', 'review', '--file', draftPath, '--item', 't-7']);
  expect(out).toContain('skill diff card');

  const livePath = path.join(core.home, 'skills', 'review', 'SKILL.md');
  expect(fs.existsSync(livePath)).toBe(false);

  await openWindow(app, {}, core);
  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  const card = side.locator('[data-skill-diff="review"]');
  await expect(card).toBeVisible();
  await expect(card).toHaveAccessibleName('Skill update · review');
  await expect(card.locator('.dc-why')).toHaveText('Linked work item: t-7');
  await expect(card.locator('.sd-diff .sd-add')).toContainText(['+Always verify edge cases.']);

  await card.locator('button[data-act="approve"]').click();
  await expect.poll(() => fs.existsSync(livePath)).toBe(true);
  expect(fs.readFileSync(livePath, 'utf8')).toBe(proposed);
  await expect(side).toContainText('Nothing waiting');

  const undone = core.run(['skill', 'undo', 'review']);
  expect(undone).toContain('removed newly added skill review');
  expect(fs.existsSync(livePath)).toBe(false);
});

test('skill_diff_card_reject_leaves_no_skill_file', async ({ app, core }) => {
  const proposed = sampleSkill('triage', 'Triage incoming issues.', 'Check priority labels first.');
  const draftPath = path.join(core.home, 'draft-triage.md');
  fs.writeFileSync(draftPath, proposed, 'utf8');

  core.run(['skill', 'propose', 'triage', '--file', draftPath]);

  await openWindow(app, {}, core);
  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  const card = side.locator('[data-skill-diff="triage"]');
  await expect(card).toBeVisible();

  await card.locator('button[data-act="reject"]').click();
  await expect(side).toContainText('Nothing waiting');

  const livePath = path.join(core.home, 'skills', 'triage', 'SKILL.md');
  expect(fs.existsSync(livePath)).toBe(false);

  const stagedDir = path.join(core.home, 'skill-state', 'staged');
  const remaining = fs.existsSync(stagedDir)
    ? fs.readdirSync(stagedDir).filter((f) => f.endsWith('.md'))
    : [];
  expect(remaining).toEqual([]);
});

test('skill_diff_revert_card_shows_revert_and_outside_banners', async ({ app, core }) => {
  const revertCard = {
    id: 'sd-revert-1',
    session_id: 'skills',
    scope: 'owner',
    kind: 'owner',
    text: 'Revert skill review to its saved backup?',
    choices: [],
    observed_at: Date.now() - 30_000,
    actionable: true,
    owner: {
      type: 'skill_diff',
      name: 'review',
      base: 'abc123',
      hunks: ['@@ -4,1 +4,1 @@\n-Skip slow checks.\n+Check tests first.'],
      outside: true,
      revert: true,
      staged: 'staged-demo',
    },
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), revertCard];
      ws.send(JSON.stringify(msg));
    });
  });

  await openWindow(app, {}, core);
  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  const card = side.locator('[data-skill-diff="review"][data-revert="true"]');
  await expect(card).toBeVisible();
  await expect(card).toHaveAccessibleName('Revert skill · review');
  await expect(card.locator('.sd-revert')).toHaveText(
    'Revert this skill? First-pass rate dropped after the last update.',
  );
  await expect(card.locator('.sd-outside')).toHaveText(
    'Proposed by a session that read outside content. Review every line carefully.',
  );
  await expect(card.locator('button[data-act="approve"]')).toHaveText('Revert skill');
  await expect(card.locator('button[data-act="reject"]')).toHaveText('Reject');
});
