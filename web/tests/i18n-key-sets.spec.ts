// V2.5-33b (ticket 167): moving catalogues between files never drops a key; the baseline is the key set per language at the move.
import { expect, test } from '@playwright/test';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mergeAreas, type AreaFile } from '../src/i18n';
import { EN, TABLES } from './i18n-tables';

test('no_key_dropped: every language keeps at least its baseline keys', async () => {
  const dir = fileURLToPath(new URL('../src/i18n/areas', import.meta.url));
  const files: Record<string, AreaFile> = {};
  for (const f of readdirSync(dir).filter((n) => n.endsWith('.ts'))) files[`./areas/${f}`] = await import(join(dir, f));
  const empty = { en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} };
  const built = mergeAreas(empty, files);
  const baseline: Record<string, string[]> = JSON.parse(readFileSync(new URL('./i18n-key-sets.json', import.meta.url), 'utf8'));
  for (const [lang, keys] of Object.entries(baseline)) expect(keys.filter((k) => !(k in built[lang as keyof typeof built])), lang).toEqual([]);
});

test('legacy_files_gone: no flat locale file remains in src/i18n', () => {
  const dir = fileURLToPath(new URL('../src/i18n', import.meta.url));
  expect(readdirSync(dir).filter((n) => n.endsWith('.ts'))).toEqual(['index.ts']);
});

/** Texts that are the same in every language on purpose, each with its English text: a text that changes is no exception any more. */
const SAME_ON_PURPOSE: Record<string, string> = {
  // Product, agent and format names.
  'machines.nunchiro': 'Nunchiro', 'machineUi.tailscale': 'Tailscale', 'onboarding.quick.git': 'Git', 'inspector.mcp': 'MCP',
  'machines.ssh': 'SSH', 'bots.face.studio.kindAcp': 'ACP', 'bots.soul': 'SOUL',
  'diffview.modeDiff': 'Diff', 'board.item.prChip': 'PR #{n}', 'board.detail.pr': 'PR', 'chat.pr.prefix': 'PR', 'board.coord.cli': 'CLI ▾',
  'bots.skills.source.claude': 'Claude',
  'bots.skills.source.codex': 'Codex', 'bots.skills.source.nunchiro': 'Nunchiro', 'providers.openrouter.harnessClaude': 'Claude Code',
  'providers.openrouter.harnessCodex': 'Codex',
  'providers.openrouter.harnessHermes': 'Hermes',
  // Commands, files, branches, keys and states as they are written elsewhere.
  'composer.bash': 'bash', 'composer.pill.tab': 'Tab ⇥', 'memory.index': 'MEMORY.md', 'templates.inspect.soul': 'SOUL.md',
  'approval.manifestFile': 'widget.toml', 'tree.main': 'main',
  'hands.pane.status.may_have_run': 'MAY_HAVE_RUN',
  // Units and badges.
  'machines.v25.ms': '{ms} ms', 'hands.pane.liveFps': '{fps} fps', 'hands.pane.liveBadge': 'LIVE',
  // Examples of what the user types, and a search word that is never shown.
  'agents.sheet.namePlaceholder': 'my-agent', 'firstrun.folderPlaceholder': '/path/to/project', 'schedule.projectHint': '/path/to/project',
  'machineUi.labelExample': 'gpu', 'notes.rolePh': 'reviewer, builder…',
  'searchWords.testCommand': 'judge',
};
/** How many texts of each group (the first word of the key) still wait for their translation. A number only goes down. */
const UNTRANSLATED: Record<string, number> = {
  about: 12, board: 1, bots: 42, chat: 3, claudeQuota: 3, composer: 130, err: 5, hands: 184, inspector: 8, lead: 29, lessons: 42,
  notes: 4, outbox: 9, pk: 30, projectsPage: 8, providers: 24, rest: 1, roleSkills: 71, schedule: 3, settings: 31, step: 30,
  turnRail: 5, wtFiles: 5,
};
const HOW =
  'Translate a new or changed text in all seven languages, add it to SAME_ON_PURPOSE with its English text only when it is a name, a command, a unit or an example that is the same in every language, and lower the number of its group in UNTRANSLATED when you translate one of its old texts';
test('no_text_stays_english_in_every_language: a text that equals English in all seven languages is on a list', () => {
  const others = Object.entries(TABLES).filter(([lang]) => lang !== 'en') as [string, Record<string, string>][];
  expect(others.map(([lang]) => lang).sort()).toEqual(['es', 'fr', 'ja', 'ko', 'pt', 'zh-Hans', 'zh-Hant']);
  const hasWords = (text: string) => /\p{L}/u.test(text.replace(/\{\w+\}/g, ''));
  const same = Object.entries(EN).filter(([key, en]) => hasWords(en) && others.every(([, table]) => (table[key] ?? en) === en)).map(([key]) => key);
  const changed = Object.entries(SAME_ON_PURPOSE).filter(([key, text]) => (EN as Record<string, string>)[key] !== text || !same.includes(key));
  expect(changed.map(([key, text]) => `${key}: "${text}" on the list, "${(EN as Record<string, string>)[key]}" now, or translated`), HOW).toEqual([]);
  const groups: Record<string, string[]> = {};
  for (const key of same) if (!(key in SAME_ON_PURPOSE)) (groups[key.split('.')[0]!] ??= []).push(key);
  const wrong = [...new Set([...Object.keys(groups), ...Object.keys(UNTRANSLATED)])].sort().filter((g) => (groups[g]?.length ?? 0) !== (UNTRANSLATED[g] ?? 0));
  expect(wrong.map((g) => `${g}: ${groups[g]?.length ?? 0} texts are English in every language, ${UNTRANSLATED[g] ?? 0} expected: ${(groups[g] ?? []).join(', ')}`), HOW).toEqual([]);
});
