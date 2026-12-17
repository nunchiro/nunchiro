// English permission-mode vocabulary lint: keeps the Canonical 5 names across English UI copy.
// Bans retired mode words across all English i18n area tables and enforces Canonical 5 names,
// the locked Full access subtitle, and the explicit exception text of the chief's seat.
import { expect, test } from '@playwright/test';
import { readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { pathToFileURL } from 'node:url';
import { EN, makeT } from './i18n-tables';

const AREAS_DIR = join(dirname(fileURLToPath(import.meta.url)), '../src/i18n/areas');

const RETIRED_PATTERNS: { name: string; re: RegExp; allowKeys?: Set<string> }[] = [
  { name: 'Bypass permissions', re: /\bbypass permissions\b/i },
  { name: 'Skip all prompts', re: /\bskip all prompts\b/i },
  { name: 'Skip permissions', re: /\bskip permissions\b/i },
  { name: 'Ask before acting', re: /\bask before acting\b/i },
  { name: 'Ask for approval', re: /\bask for approval\b/i },
  { name: "Don't ask", re: /\bdon['’]?t ask\b/i },
  { name: 'Approve for me', re: /\bapprove for me\b/i },
  { name: 'Approval required', re: /\bapproval required\b/i },
  { name: 'Auto-accept edits', re: /\bauto-accept edits\b/i },
  {
    name: 'Ask every time',
    re: /\bask every time\b/i,
    // Codex rate-limit reset probe cadence (not a permission mode).
    allowKeys: new Set(['usage.reset.mode.ask', 'usage.reset.cond.foot']),
  },
  {
    name: 'Ask first',
    re: /^ask first$/i,
  },
  {
    name: 'Edit files',
    re: /^edit files$/i,
  },
  {
    name: 'Normal (permission mode)',
    re: /^normal$/i,
    // Non-permission settings such as placement priority, chat view/type, or font weight may still use "Normal".
    allowKeys: new Set([
      'chat.view.normal',
      'chatType.normal',
      'machines.placement.normal',
      'settings.density.normal',
      'settings.fontWeight.normal',
      'theme.normal',
    ]),
  },
  {
    name: 'YOLO',
    re: /\byolo\b/i,
  },
];

async function loadAllEnglishStrings(): Promise<{ file: string; key: string; text: string }[]> {
  const entries: { file: string; key: string; text: string }[] = [];
  const files = readdirSync(AREAS_DIR)
    .filter((f) => f.endsWith('.ts'))
    .sort();
  for (const file of files) {
    const mod = (await import(pathToFileURL(join(AREAS_DIR, file)).href)) as { en?: Record<string, unknown> };
    if (!mod.en || typeof mod.en !== 'object') continue;
    for (const [key, val] of Object.entries(mod.en)) {
      if (typeof val === 'string') entries.push({ file, key, text: val });
    }
  }
  return entries;
}

test('english_i18n_bans_retired_permission_mode_words', async () => {
  const all = await loadAllEnglishStrings();
  expect(all.length).toBeGreaterThan(200);
  const violations: string[] = [];
  for (const { file, key, text } of all) {
    for (const rule of RETIRED_PATTERNS) {
      if (rule.allowKeys?.has(key)) continue;
      if (rule.re.test(text)) {
        violations.push(`${file} [${key}] matched retired "${rule.name}": ${JSON.stringify(text)}`);
      }
    }
  }
  // Search words for default permissions must not carry retired yolo/bypass words.
  const searchRow = all.find((e) => e.key === 'searchWords.newDefaultPermissions');
  expect(searchRow).toBeDefined();
  if (searchRow && /\b(yolo|bypass)\b/i.test(searchRow.text)) {
    violations.push(`${searchRow.file} [${searchRow.key}] contains retired word: ${JSON.stringify(searchRow.text)}`);
  }
  expect(violations, violations.join('\n')).toEqual([]);
});

test('canonical_five_labels_subtitle_and_home_exception_are_locked', () => {
  const t = makeT('en', 'en');
  // Canonical 5 in mode-list
  expect(t('mode.manual')).toBe('Manual');
  expect(t('mode.accept edits')).toBe('Accept edits');
  expect(t('mode.plan')).toBe('Plan');
  expect(t('mode.auto')).toBe('Auto');
  expect(t('mode.bypass permissions')).toBe('Full access');
  expect(t('mode.rowSkip')).toBe('Full access on');
  expect((EN as Record<string, string>)['mode.fullSubtitle']).toBe(
    'No session prompts when unlocked · Pay & Mac grants stay gated',
  );
  expect((EN as Record<string, string>)['mode.skipLocked']).toBe('Allow Full access in Settings.');

  // Agents, machines-access, leader-tasks, providers-manage, errors-core
  expect(t('agents.new.permAsk')).toBe('Manual');
  expect(t('agents.new.permEdits')).toBe('Accept edits');
  expect(t('agents.new.permYolo')).toBe('Full access');
  expect(t('machinesAccess.level.approval-required')).toBe('Manual');
  expect(t('machinesAccess.level.auto-accept-edits')).toBe('Accept edits');
  expect(t('machinesAccess.level.auto')).toBe('Auto');
  expect(t('machinesAccess.level.full-access')).toBe('Full access');
  expect(t('lead.seats.askShort')).toBe('Manual');
  expect(t('lead.seats.editsShort')).toBe('Accept edits');
  expect(t('lead.seats.autoShort')).toBe('Auto');
  expect(t('providersManage.bypassOff')).toContain('Full access');
  expect(t('err.c.bypassOff')).toContain('Full access');

  // The chief's seat: its explicit exception text
  expect(t('assistants.modeDesc')).toContain(
    'Full access still asks before shell commands unless the mode is Full access, shell included.',
  );
});

// The mode and its shell exception are not the chief's alone: the core gives them to every Claude session in the Home
// folder (sessions/launch.rs). Copy that names only the chief's title would hide that another Claude bot there runs shell
// commands without asking.
const HOME_SCOPE = {
  en: 'every other Claude session in the Home folder',
  ko: '홈 폴더의 다른 모든 Claude 세션',
  ja: 'ホームフォルダーのほかのすべての Claude セッション',
  'zh-Hans': '主目录文件夹中的所有其他 Claude 会话',
  'zh-Hant': '家目錄資料夾中的所有其他 Claude 工作階段',
  es: 'todas las demás sesiones de Claude en la carpeta de Inicio',
  fr: 'toutes les autres sessions Claude du dossier de l’accueil',
  pt: 'todas as outras sessões do Claude na pasta do Início',
} as const;

test('home_mode_copy_names_the_home_folder_scope_in_every_language', () => {
  for (const [lang, scope] of Object.entries(HOME_SCOPE)) {
    const t = makeT(lang as keyof typeof HOME_SCOPE, lang);
    for (const key of ['approvals.full.home', 'assistants.modeDesc'] as const) {
      const text = t(key, { title: 'Partner' });
      expect(text, `${lang} ${key}`).toContain('Partner');
      expect(text, `${lang} ${key}`).toContain(scope);
    }
  }
});
