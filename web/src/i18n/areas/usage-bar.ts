// Ticket 1031: the status bar's usage block and its popover (chrome/UsageBlock.tsx). English only (owner rule 11-21:
// the other languages get one pass before the public release; a missing key shows English).
declare module '../index' {
  interface AreaKeys {
    'usageBar.used': true;
    'usageBar.noData': true;
    'usageBar.all': true;
    'usageBar.density': true;
    'usageBar.detailed': true;
    'usageBar.compact': true;
    'usageBar.resetsIn': true;
    'usageBar.session': true;
    'usageBar.weekly': true;
    'usageBar.details': true;
    'usageBar.oneReset': true;
    'usageBar.resetsOff': true;
    'usageBar.resetsNote': true;
    'usageBar.asOf': true;
  }
}

export const en = {
  'usageBar.used': 'Used',
  'usageBar.noData': 'no data',
  'usageBar.all': 'all accounts',
  'usageBar.density': 'Density',
  'usageBar.detailed': 'Detailed',
  'usageBar.compact': 'Compact',
  'usageBar.resetsIn': 'Resets in {time}',
  'usageBar.session': '5h',
  'usageBar.weekly': 'wk',
  'usageBar.details': 'Usage details & history',
  'usageBar.oneReset': '1 reset',
  'usageBar.resetsOff': 'Codex resets: off',
  'usageBar.resetsNote': 'Turning it on starts nothing. Refresh then runs your own codex once per account.',
  'usageBar.asOf': 'as of {time}', // ticket 1036: a Claude record older than 10 minutes
};

export const ko = {
  'usageBar.used': '사용',
  'usageBar.noData': '데이터 없음',
  'usageBar.all': '모든 계정',
  'usageBar.density': '밀도',
  'usageBar.detailed': '자세히',
  'usageBar.compact': '간단히',
  'usageBar.resetsIn': '{time} 후 초기화',
  'usageBar.session': '5시간',
  'usageBar.weekly': '주',
  'usageBar.details': '사용량 세부 정보와 기록',
  'usageBar.oneReset': '리셋권 1장',
  'usageBar.resetsOff': 'Codex 리셋권: 꺼짐',
  'usageBar.resetsNote': '켜도 아무것도 시작하지 않습니다. 새로고침하면 계정마다 내 codex를 한 번 실행합니다.',
  'usageBar.asOf': '{time} 기준',
};

export const ja = {
  'usageBar.used': '使用済み',
  'usageBar.noData': 'データなし',
  'usageBar.all': 'すべてのアカウント',
  'usageBar.density': '密度',
  'usageBar.detailed': '詳細',
  'usageBar.compact': 'コンパクト',
  'usageBar.resetsIn': '{time} 後にリセット',
  'usageBar.session': '5 時間',
  'usageBar.weekly': '週',
  'usageBar.details': '使用量の詳細と履歴',
  'usageBar.oneReset': 'リセット券 1 枚',
  'usageBar.resetsOff': 'Codex リセット券：オフ',
  'usageBar.resetsNote': 'オンにしても何も始まりません。その後「更新」でアカウントごとに自分の codex を 1 回実行します。',
  'usageBar.asOf': '{time} 時点',
};

export const zhHans = {
  'usageBar.used': '已用',
  'usageBar.noData': '无数据',
  'usageBar.all': '所有账户',
  'usageBar.density': '密度',
  'usageBar.detailed': '详细',
  'usageBar.compact': '紧凑',
  'usageBar.resetsIn': '{time} 后重置',
  'usageBar.session': '5 小时',
  'usageBar.weekly': '周',
  'usageBar.details': '用量详情与历史',
  'usageBar.oneReset': '1 次重置',
  'usageBar.resetsOff': 'Codex 重置：关闭',
  'usageBar.resetsNote': '开启它不会启动任何东西。之后“刷新”会为每个账户运行一次你自己的 codex。',
  'usageBar.asOf': '截至 {time}',
};

export const zhHant = {
  'usageBar.used': '已使用',
  'usageBar.noData': '沒有資料',
  'usageBar.all': '所有帳戶',
  'usageBar.density': '密度',
  'usageBar.detailed': '詳細',
  'usageBar.compact': '緊湊',
  'usageBar.resetsIn': '{time}後重置',
  'usageBar.session': '5 小時',
  'usageBar.weekly': '週',
  'usageBar.details': '用量詳細資料與記錄',
  'usageBar.oneReset': '1 張重置券',
  'usageBar.resetsOff': 'Codex 重置券：關閉',
  'usageBar.resetsNote': '開啟後不會啟動任何東西。之後重新整理時，會為每個帳戶執行一次你自己的 codex。',
  'usageBar.asOf': '截至 {time}',
};

export const es = {
  'usageBar.used': 'Usado',
  'usageBar.noData': 'sin datos',
  'usageBar.all': 'todas las cuentas',
  'usageBar.density': 'Densidad',
  'usageBar.detailed': 'Detallada',
  'usageBar.compact': 'Compacta',
  'usageBar.resetsIn': 'Se reinicia en {time}',
  'usageBar.session': '5 h',
  'usageBar.weekly': 'sem.',
  'usageBar.details': 'Detalles e historial de uso',
  'usageBar.oneReset': '1 reinicio',
  'usageBar.resetsOff': 'Reinicios de Codex: desactivado',
  'usageBar.resetsNote': 'Activarlo no inicia nada. Después, Actualizar ejecuta tu propio codex una vez por cuenta.',
  'usageBar.asOf': 'a las {time}',
};

export const fr = {
  'usageBar.used': 'Utilisé',
  'usageBar.noData': 'pas de données',
  'usageBar.all': 'tous les comptes',
  'usageBar.density': 'Densité',
  'usageBar.detailed': 'Détaillée',
  'usageBar.compact': 'Compacte',
  'usageBar.resetsIn': 'Réinitialisation dans {time}',
  'usageBar.session': '5 h',
  'usageBar.weekly': 'sem.',
  'usageBar.details': 'Détails et historique d’utilisation',
  'usageBar.oneReset': '1 réinitialisation',
  'usageBar.resetsOff': 'Réinitialisations Codex : désactivées',
  'usageBar.resetsNote': 'L’activer ne lance rien. Actualiser exécute ensuite votre propre codex une fois par compte.',
  'usageBar.asOf': 'à {time}',
};

export const pt = {
  'usageBar.used': 'Usado',
  'usageBar.noData': 'sem dados',
  'usageBar.all': 'todas as contas',
  'usageBar.density': 'Densidade',
  'usageBar.detailed': 'Detalhada',
  'usageBar.compact': 'Compacta',
  'usageBar.resetsIn': 'Redefine em {time}',
  'usageBar.session': '5h',
  'usageBar.weekly': 'sem',
  'usageBar.details': 'Detalhes e histórico de uso',
  'usageBar.oneReset': '1 redefinição',
  'usageBar.resetsOff': 'Redefinições do Codex: desligadas',
  'usageBar.resetsNote': 'Ativar não inicia nada. Atualizar então executa o seu próprio codex uma vez por conta.',
  'usageBar.asOf': 'em {time}',
};
