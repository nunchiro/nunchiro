// Per-bot local skills: scan local roots, copy attach, reversible symlink move-from-global,
// ineligible filtering, restore to global, and remove — all inside isolated scratch homes.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { mates, repo, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

function skillMd(name: string, description: string, body = 'Follow these steps.'): string {
  return `---\nname: ${name}\ndescription: ${description}\n---\n# ${name}\n\n${body}\n`;
}

async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await expect(app.locator('[data-bots]')).toBeVisible();
}

test('bot_local_skills: scan, copy attach, multi-file guard, reversible symlink move, disabled backups restore, and remove', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [
    { id: 'bot-ori', name: 'Ori', job: 'Reviews changes before they land.', project },
  ]);

  // Seed isolated local skills under core's sentinel HOME (never real $HOME).
  const sentinelHome = path.join(core.home, 'sentinel-home');
  const claudeDir = path.join(sentinelHome, '.claude', 'skills', 'daily-triage');
  fs.mkdirSync(claudeDir, { recursive: true });
  fs.writeFileSync(path.join(claudeDir, 'SKILL.md'), skillMd('daily-triage', 'Summarize open PRs.'));

  // Multi-file skill with supporting references/api.md: Move must be disabled, Copy allowed.
  const multiDir = path.join(sentinelHome, '.claude', 'skills', 'api-guide');
  fs.mkdirSync(path.join(multiDir, 'references'), { recursive: true });
  fs.writeFileSync(path.join(multiDir, 'SKILL.md'), skillMd('api-guide', 'Reference API guide.'));
  fs.writeFileSync(path.join(multiDir, 'references', 'api.md'), '# API Reference\n');

  // Single-file symlinked skill: Move-global unlinks symlink with reversible backup, keeping target intact.
  const syncedTarget = path.join(core.home, 'synced-skills', 'release-notes');
  fs.mkdirSync(syncedTarget, { recursive: true });
  fs.writeFileSync(path.join(syncedTarget, 'SKILL.md'), skillMd('release-notes', 'Draft weekly release notes.'));
  const agentsSkillsRoot = path.join(sentinelHome, '.agents', 'skills');
  fs.mkdirSync(agentsSkillsRoot, { recursive: true });
  const agentsLink = path.join(agentsSkillsRoot, 'release-notes');
  fs.symlinkSync(syncedTarget, agentsLink);

  const codexOversized = path.join(sentinelHome, '.codex', 'skills', 'huge-skill');
  fs.mkdirSync(codexOversized, { recursive: true });
  fs.writeFileSync(
    path.join(codexOversized, 'SKILL.md'),
    skillMd('huge-skill', 'Too big to attach.', 'x'.repeat(34 * 1024)),
  );

  await openWindow(app, {}, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bot="bot-ori"]').click();

  const page = app.locator('[data-bot-page="bot-ori"]');
  const skillsCard = page.locator('[data-bot-skills]');
  await expect(skillsCard).toBeVisible();
  await expect(skillsCard).toContainText('0 of 12');

  // Open local skill picker and verify scan results + ineligible filtering + multi-file guard.
  await skillsCard.locator('[data-bot-skills-add]').click();
  const picker = skillsCard.locator('[data-bot-skills-picker]');
  await expect(picker).toBeVisible();

  const claudeCand = picker.locator('[data-local-skill="claude:daily-triage"]');
  await expect(claudeCand).toBeVisible();
  await expect(claudeCand).toContainText('Claude');
  await expect(claudeCand).toContainText('Summarize open PRs.');

  const multiCand = picker.locator('[data-local-skill="claude:api-guide"]');
  await expect(multiCand).toBeVisible();
  await expect(multiCand.locator('[data-multifile-note]')).toContainText('Has 1 extra file');
  await expect(multiCand.locator('[data-mode="move_global"] input[type="radio"]')).toBeDisabled();
  await expect(multiCand.locator('[data-mode="copy"] input[type="radio"]')).toBeChecked();

  const agentsCand = picker.locator('[data-local-skill="agents:release-notes"]');
  await expect(agentsCand).toBeVisible();
  await expect(agentsCand).toContainText('Agents');
  await expect(agentsCand).toContainText('symlink');
  await expect(agentsCand.locator('[data-mode="move_global"] input[type="radio"]')).toBeEnabled();
  await expect(agentsCand.locator('[data-mode="move_global"] input[type="radio"]')).toBeChecked();

  const hugeCand = picker.locator('[data-local-skill="codex:huge-skill"]');
  await expect(hugeCand).toBeVisible();
  await expect(hugeCand).toHaveAttribute('data-ineligible', 'true');
  await expect(hugeCand.locator('[data-ineligible-reason]')).toContainText('too large');
  await expect(hugeCand.locator('[data-local-skill-attach]')).toHaveCount(0);

  // 1. Multi-file candidate attaches in Copy mode only, keeping supporting files intact.
  await picker.locator('[data-local-skill-attach="claude:api-guide"]').click();
  const multiRow = skillsCard.locator('[data-bot-skill="api-guide"]');
  await expect(multiRow).toBeVisible();
  await expect(multiRow.locator('[data-moved-from]')).toHaveCount(0);
  expect(fs.existsSync(path.join(multiDir, 'references', 'api.md'))).toBe(true);
  expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'skills', 'api-guide', 'SKILL.md'))).toBe(true);

  // 2. Move-global on symlinked skill disables global symlink with reversible backup, keeping target intact.
  await picker.locator('[data-local-skill-attach="agents:release-notes"]').click();

  const movedRow = skillsCard.locator('[data-bot-skill="release-notes"]');
  await expect(movedRow).toBeVisible();
  await expect(movedRow.locator('[data-moved-from="agents"]')).toContainText('Moved from global');
  await expect(movedRow.locator('[data-bot-skill-restore="release-notes"]')).toHaveAttribute(
    'aria-label',
    'Restore release-notes to global skills',
  );
  await expect(movedRow.locator('[data-bot-skill-remove="release-notes"]')).toHaveAttribute(
    'aria-label',
    'Remove release-notes from this bot',
  );
  await expect(skillsCard).toContainText('2 of 12');

  expect(fs.existsSync(agentsLink)).toBe(false);
  expect(fs.existsSync(path.join(syncedTarget, 'SKILL.md'))).toBe(true);
  expect(fs.existsSync(path.join(core.home, 'disabled-global-skills', 'agents', 'release-notes', 'backup.json'))).toBe(true);

  // 3. Removing a moved skill without restoring leaves its backup visible and 1-click restorable in the UI.
  await movedRow.locator('[data-bot-skill-remove="release-notes"]').click();
  await expect(movedRow).toHaveCount(0);
  const disabledSection = skillsCard.locator('[data-bot-skills-disabled-globals]');
  await expect(disabledSection).toBeVisible();
  const backupRow = disabledSection.locator('[data-disabled-global="agents:release-notes"]');
  await expect(backupRow).toBeVisible();
  await backupRow.locator('[data-disabled-global-restore="agents:release-notes"]').click();
  await expect(skillsCard.locator('[data-bot-skills-notice]')).toContainText('Restored release-notes');
  await expect(disabledSection).toHaveCount(0);
  expect(fs.lstatSync(agentsLink).isSymbolicLink()).toBe(true);
  expect(fs.readlinkSync(agentsLink)).toBe(syncedTarget);

  // 4. Move daily-triage and use "Remove & restore" to remove bot copy and restore global in one click.
  await picker.locator('[data-local-skill-attach="claude:daily-triage"]').click();
  const dailyRow = skillsCard.locator('[data-bot-skill="daily-triage"]');
  await expect(dailyRow).toBeVisible();
  expect(fs.existsSync(claudeDir)).toBe(false);
  await dailyRow.locator('[data-bot-skill-remove-restore="daily-triage"]').click();
  await expect(dailyRow).toHaveCount(0);
  await expect(disabledSection).toHaveCount(0);
  expect(fs.existsSync(path.join(claudeDir, 'SKILL.md'))).toBe(true);

  // 5. Remove remaining attached skill and verify cleanup.
  await multiRow.locator('[data-bot-skill-remove="api-guide"]').click();
  await expect(multiRow).toHaveCount(0);
  await expect(skillsCard).toContainText('0 of 12');
  expect(fs.existsSync(path.join(core.home, 'team', 'bot-ori', 'skills', 'api-guide', 'SKILL.md'))).toBe(false);
});
