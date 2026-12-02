// Phase 3 settings shell: the names of the rail's five sections that no earlier page used (General and Appearance reuse
// `settings.page.*`). The other seven languages follow docs/i18n-terms.md (2026-12-02 delta, docs/i18n/native-read-2026-11-30.md).
declare module '../index' {
  interface AreaKeys {
    'settings.shell.accounts': true;
    'settings.shell.machines': true;
    'settings.shell.safety': true;
  }
}

export const en = {
  'settings.shell.accounts': 'Accounts & Models',
  'settings.shell.machines': 'Machines',
  'settings.shell.safety': 'Safety & Trust',
};

export const ko = {
  'settings.shell.accounts': '계정 및 모델',
  'settings.shell.machines': '머신',
  'settings.shell.safety': '안전 및 신뢰',
};

export const ja = {
  'settings.shell.accounts': 'アカウントとモデル',
  'settings.shell.machines': 'マシン',
  'settings.shell.safety': '安全と信頼',
};

export const zhHans = {
  'settings.shell.accounts': '账户与模型',
  'settings.shell.machines': '机器',
  'settings.shell.safety': '安全与信任',
};

export const zhHant = {
  'settings.shell.accounts': '帳戶與模型',
  'settings.shell.machines': '機器',
  'settings.shell.safety': '安全與信任',
};

export const es = {
  'settings.shell.accounts': 'Cuentas y modelos',
  'settings.shell.machines': 'Máquinas',
  'settings.shell.safety': 'Seguridad y confianza',
};

export const fr = {
  'settings.shell.accounts': 'Comptes et modèles',
  'settings.shell.machines': 'Machines',
  'settings.shell.safety': 'Sécurité et confiance',
};

export const pt = {
  'settings.shell.accounts': 'Contas e modelos',
  'settings.shell.machines': 'Máquinas',
  'settings.shell.safety': 'Segurança e confiança',
};
