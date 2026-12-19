// English banned-word lint for retired Settings and Bot nouns. The locked nouns are `Machines`, `Phone & web access`,
// `Needs you`, `Schedules`, and `Bot` (replacing `assistant` and `teammate`).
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
  { name: 'Teammate (now Bot)', re: /\bteammates?\b/i },
  { name: 'Assistant (now Bot)', re: /\bassistants?\b/i },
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

// Apple's official macOS System Settings > Privacy & Security pane is named "Automation".
const ALLOWED_MACOS_TCC_KEYS = new Set([
  'hands.tcc.grant.automationNotes',
  'hands.tcc.grant.automationSystemEvents',
]);

test('english_i18n_bans_retired_settings_nouns', async () => {
  const all = await loadEnglish();
  expect(all.length).toBeGreaterThan(200);
  const violations: string[] = [];
  for (const { file, key, text } of all) {
    for (const rule of RETIRED) {
      if (rule.name.startsWith('Automations ') && ALLOWED_MACOS_TCC_KEYS.has(key)) continue;
      if (rule.re.test(text)) violations.push(`${file} [${key}] matched retired "${rule.name}": ${JSON.stringify(text)}`);
    }
  }
  expect(violations, violations.join('\n')).toEqual([]);
});
