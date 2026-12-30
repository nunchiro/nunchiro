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
    // When an agent may use a Codex reset, in the menu and in the line that sums it up (not a permission mode).
    allowKeys: new Set(['usage.reset.mode.ask', 'usage.reset.cond.foot', 'usage.limit.modeAsk']),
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

// The mode is the Home folder's Claude permission policy, not the chief's alone and not all of the chief's: every Claude
// session in that folder takes it, so the chief only when it runs Claude (a Codex or ACP chief has its own path), and two
// launches stay stricter (sessions/launch.rs prepare_claude_home_lock: a side chat is Manual; a start the owner did not
// make in the app stops at Accept edits). Per language: the folder, the chief's condition, the two limits.
const HOME_POLICY = {
  en: ['Home folder', 'Partner when it runs Claude', 'side chats stay Manual', 'starts you do not make in the app stop at Accept edits'],
  ko: ['홈 폴더', 'Partner도 Claude로 실행될 때', '보조 채팅은 수동으로 유지', '앱에서 직접 시작하지 않은 세션은 편집 수락까지'],
  ja: ['ホームフォルダー', 'Claude で動くときのPartner', 'サイドチャットは手動のまま', 'アプリで自分が開始していないセッションは「編集を承認」まで'],
  'zh-Hans': ['主目录文件夹', 'Partner运行 Claude 时', '侧边聊天保持“手动”', '不是你在应用中启动的会话最高为“接受编辑”'],
  'zh-Hant': ['家目錄資料夾', 'Partner執行 Claude 時', '側邊聊天維持「手動」', '不是你在應用程式中啟動的工作階段最高為「接受編輯」'],
  es: ['carpeta de Inicio', 'Partner cuando usa Claude', 'los chats laterales se quedan en Manual', 'las sesiones que no inicias tú en la app llegan como máximo a Aceptar ediciones'],
  fr: ['dossier de l’accueil', 'Partner quand ce bot utilise Claude', 'les discussions latérales restent en Manuel', 'les sessions que vous ne démarrez pas dans l’application s’arrêtent à Accepter les modifications'],
  pt: ['pasta do Início', 'Partner quando usa o Claude', 'conversas laterais ficam em Manual', 'sessões que você não inicia no app vão no máximo até Aceitar edições'],
} as const;

test('home_mode_copy_states_the_home_claude_policy_and_its_limits_in_every_language', () => {
  for (const [lang, phrases] of Object.entries(HOME_POLICY)) {
    const t = makeT(lang as keyof typeof HOME_POLICY, lang);
    for (const key of ['approvals.full.home', 'assistants.modeDesc'] as const) {
      const text = t(key, { title: 'Partner' }).toLowerCase();
      for (const phrase of phrases) expect(text, `${lang} ${key}`).toContain(phrase.toLowerCase());
    }
  }
});
