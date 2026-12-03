// Ticket 391: the strings the Providers page (Settings > Providers, final.html scene a) added over the Accounts page's.
declare module '../index' {
  interface AreaKeys {
    'providersPage.forAll': true;
    'providersPage.agentDesc': true;
    'providersPage.shell': true;
    'providersPage.login': true;
    'providersPage.calm': true;
    'providersPage.advanced': true;
    'providersPage.emptyIsDefault': true;
    'providersPage.defaultAccount': true;
    'providersPage.defaultAccountAria': true;
    'providersPage.perProject': true;
    'providersPage.argsChip': true;
    'providersPage.argsChipAria': true;
    'providersPage.n': true;
  }
}

export const en = {
  'providersPage.forAll': 'For every agent',
  'providersPage.agentDesc': 'New session ({key}) starts this agent. Agents turned off under Use are not shown.',
  'providersPage.shell': 'Plain shell',
  'providersPage.login': 'Connection & sign-in',
  'providersPage.calm': 'No problem found. A later connection or sign-in problem shows here.',
  'providersPage.advanced': 'Advanced',
  'providersPage.emptyIsDefault': 'Empty means the agent’s default',
  'providersPage.defaultAccount': 'Default account',
  'providersPage.defaultAccountAria': 'Default account · {name}',
  'providersPage.perProject': 'Per project',
  'providersPage.argsChip': 'Arguments set: hooks off',
  'providersPage.argsChipAria': '{name} runs with arguments, so Nunchiro’s hooks are off. Open the hook switch',
  'providersPage.n': '{n}',
};
export const ko = {
  'providersPage.forAll': '모든 에이전트 공통',
  'providersPage.agentDesc': '새 세션({key})을 누르면 이 에이전트가 시작됩니다. 사용을 끈 에이전트는 표시되지 않습니다.',
  'providersPage.shell': '일반 셸',
  'providersPage.login': '연결·로그인',
  'providersPage.calm': '문제가 없습니다. 나중에 연결이나 로그인에 문제가 생기면 여기에 표시됩니다.',
  'providersPage.advanced': '고급',
  'providersPage.emptyIsDefault': '비워 두면 에이전트 기본값',
  'providersPage.defaultAccount': '기본 계정',
  'providersPage.defaultAccountAria': '기본 계정 · {name}',
  'providersPage.perProject': '프로젝트별',
  'providersPage.argsChip': '인수 있음: 훅 꺼짐',
  'providersPage.argsChipAria': '{name}에 인수가 있어 Nunchiro 훅이 꺼져 있습니다. 훅 스위치 열기',
  'providersPage.n': '{n}개',
};
export const ja = {
  'providersPage.forAll': 'すべてのエージェント共通',
  'providersPage.agentDesc': '新規セッション（{key}）が選ぶエージェント。使用をオフにしたエージェントは一覧から外れます。',
  'providersPage.shell': '通常のシェル',
  'providersPage.login': '接続・ログイン',
  'providersPage.calm': '問題はありません。あとで接続やログインに問題があると、ここに表示されます。',
  'providersPage.advanced': '詳細設定',
  'providersPage.emptyIsDefault': '空のままならエージェントのデフォルト値',
  'providersPage.defaultAccount': 'デフォルトのアカウント',
  'providersPage.defaultAccountAria': 'デフォルトのアカウント · {name}',
  'providersPage.perProject': 'プロジェクト別',
  'providersPage.argsChip': '引数あり：フックはオフ',
  'providersPage.argsChipAria': '{name} は引数付きで実行されるため Nunchiro のフックはオフです。フックのスイッチを開く',
  'providersPage.n': '{n} 件',
};
export const zhHans = {
  'providersPage.forAll': '所有代理通用',
  'providersPage.agentDesc': '新建会话 ({key}) 时启动此代理。关闭“使用”的代理不在列表中。',
  'providersPage.shell': '普通 Shell',
  'providersPage.login': '连接与登录',
  'providersPage.calm': '没有问题。以后连接或登录出现问题时会显示在这里。',
  'providersPage.advanced': '高级',
  'providersPage.emptyIsDefault': '留空即为代理默认值',
  'providersPage.defaultAccount': '默认账户',
  'providersPage.defaultAccountAria': '默认账户 · {name}',
  'providersPage.perProject': '按项目',
  'providersPage.argsChip': '有参数：钩子已关闭',
  'providersPage.argsChipAria': '{name} 带参数运行，因此 Nunchiro 钩子已关闭。打开钩子开关',
  'providersPage.n': '{n} 个',
};
export const zhHant = {
  'providersPage.forAll': '所有代理通用',
  'providersPage.agentDesc': '「新增工作階段」（{key}）會啟動此代理。在「使用」中關閉的代理不會顯示。',
  'providersPage.shell': '一般 shell',
  'providersPage.login': '連線與登入',
  'providersPage.calm': '沒有問題。之後連線或登入出現問題時會顯示在這裡。',
  'providersPage.advanced': '進階',
  'providersPage.emptyIsDefault': '留空即為代理預設值',
  'providersPage.defaultAccount': '預設帳戶',
  'providersPage.defaultAccountAria': '預設帳戶 · {name}',
  'providersPage.perProject': '依專案',
  'providersPage.argsChip': '有引數：掛鉤已關閉',
  'providersPage.argsChipAria': '{name} 帶引數執行，因此 Nunchiro 掛鉤已關閉。前往掛鉤開關',
  'providersPage.n': '{n} 個',
};
export const es = {
  'providersPage.forAll': 'Para todos los agentes',
  'providersPage.agentDesc': 'Nueva sesión ({key}) inicia este agente. Los agentes con Usar desactivado no aparecen.',
  'providersPage.shell': 'Shell simple',
  'providersPage.login': 'Conexión e inicio de sesión',
  'providersPage.calm': 'Sin problemas. Aquí aparecerá cualquier problema posterior de conexión o de inicio de sesión.',
  'providersPage.advanced': 'Avanzado',
  'providersPage.emptyIsDefault': 'Vacío: el valor predeterminado del agente',
  'providersPage.defaultAccount': 'Cuenta predeterminada',
  'providersPage.defaultAccountAria': 'Cuenta predeterminada · {name}',
  'providersPage.perProject': 'Por proyecto',
  'providersPage.argsChip': 'Con argumentos: hooks desactivados',
  'providersPage.argsChipAria': '{name} se ejecuta con argumentos, así que los hooks de Nunchiro están desactivados. Abrir el interruptor de hooks',
  'providersPage.n': '{n}',
};
export const fr = {
  'providersPage.forAll': 'Pour tous les agents',
  'providersPage.agentDesc': 'L’agent que choisit Nouvelle session ({key}). Un agent dont Utiliser est désactivé n’y figure pas.',
  'providersPage.shell': 'Shell simple',
  'providersPage.login': 'Connexion et identification',
  'providersPage.calm': 'Aucun problème. Un problème de connexion ou d’identification s’affichera ici.',
  'providersPage.advanced': 'Avancé',
  'providersPage.emptyIsDefault': 'Vide : la valeur par défaut de l’agent',
  'providersPage.defaultAccount': 'Compte par défaut',
  'providersPage.defaultAccountAria': 'Compte par défaut · {name}',
  'providersPage.perProject': 'Par projet',
  'providersPage.argsChip': 'Arguments définis : hooks désactivés',
  'providersPage.argsChipAria': '{name} s’exécute avec des arguments, donc les hooks de Nunchiro sont désactivés. Ouvrir l’interrupteur des hooks',
  'providersPage.n': '{n}',
};
export const pt = {
  'providersPage.forAll': 'Para todos os agentes',
  'providersPage.agentDesc': 'Nova sessão ({key}) inicia este agente. Agentes desativados em Usar não aparecem.',
  'providersPage.shell': 'Shell simples',
  'providersPage.login': 'Conexão e login',
  'providersPage.calm': 'Sem problemas. Um problema de conexão ou de login aparecerá aqui.',
  'providersPage.advanced': 'Avançado',
  'providersPage.emptyIsDefault': 'Vazio: o padrão do agente',
  'providersPage.defaultAccount': 'Conta padrão',
  'providersPage.defaultAccountAria': 'Conta padrão · {name}',
  'providersPage.perProject': 'Por projeto',
  'providersPage.argsChip': 'Com argumentos: hooks desativados',
  'providersPage.argsChipAria': '{name} roda com argumentos, então os hooks do Nunchiro estão desativados. Abrir o interruptor de hooks',
  'providersPage.n': '{n}',
};
