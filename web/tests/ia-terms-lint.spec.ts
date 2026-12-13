// SET-IA-01 (OD-13): English banned-word lint for the retired Settings nouns. The locked nouns are `Machines`,
// `Phone & web access`, `Needs you` and `Schedules`. The `Bot` row (`assistant` / `teammate`, BOT-NOUN-01 in SP4a) and the
// `Lead` row (`Coordinator`, INSPECTOR-01 in SP6b) are added by those tickets, not here.
import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const AREAS_DIR = join(dirname(fileURLToPath(import.meta.url)), '../src/i18n/areas');

const RETIRED: { name: string; re: RegExp }[] = [
  { name: 'Environments (now Machines)', re: /\benvironments\b/i },
  { name: 'Sharing & access (now Phone & web access)', re: /\bsharing (&|and) access\b/i },
  { name: 'Phone and web access (now Phone & web access)', re: /\bphone and web access\b/i },
  { name: 'Phones (now Phone & web access)', re: /\bphones\b/i },
  { name: 'Your turn (now Needs you)', re: /\byour turn\b/i },
  { name: 'Automations (now Schedules)', re: /\bautomations?\b/i },
  { name: 'Scheduled as a noun (now Schedules)', re: /^scheduled$/i },
  { name: 'Edit task (now Edit schedule)', re: /\bedit task\b/i },
  { name: 'Paired machines (Machines is the one machine list)', re: /\bpaired machines\b/i },
];

async function loadEnglish(): Promise<{ file: string; key: string; text: string }[]> {
  const entries: { file: string; key: string; text: string }[] = [];
  for (const file of readdirSync(AREAS_DIR).filter((f) => f.endsWith('.ts')).sort()) {
    const mod = (await import(pathToFileURL(join(AREAS_DIR, file)).href)) as { en?: Record<string, unknown> };
    if (!mod.en || typeof mod.en !== 'object') continue;
    for (const [key, val] of Object.entries(mod.en)) if (typeof val === 'string') entries.push({ file, key, text: val });
  }
  return entries;
}

test('english_i18n_bans_retired_settings_nouns', async () => {
  const all = await loadEnglish();
  expect(all.length).toBeGreaterThan(200);
  const violations: string[] = [];
  for (const { file, key, text } of all) {
    for (const rule of RETIRED) {
      if (rule.re.test(text)) violations.push(`${file} [${key}] matched retired "${rule.name}": ${JSON.stringify(text)}`);
    }
  }
  expect(violations, violations.join('\n')).toEqual([]);
});

test('new_ia_strings_avoid_assistant_and_teammate', async () => {
  // SP2e adds no Bot or Lead noun; the strings it edits must not reach for the words BOT-NOUN-01 owns.
  const all = await loadEnglish();
  const edited = [
    'settings.page.machines',
    'settings.page.browser',
    'settings.row.browserTitle',
    'page.browser',
    'summary.access',
    'palette.state.you',
    'field.browserAccess',
    'settings.row.browserAllow',
    'board.watch.opt.you',
    'board.task.yourTurn',
    'board.filter.you',
    'extView.hooksNunchiroNote',
    'tree.strip.o',
    'settings.scope.removed',
    'machines.muteAlerts',
  ];
  for (const k of edited) {
    const row = all.find((e) => e.key === k);
    expect(row, k).toBeDefined();
    expect(row!.text, k).not.toMatch(/\b(assistant|teammate)s?\b/i);
  }
});
