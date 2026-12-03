// Phase 3 PR 2: the one default picker (Provider, Model, Thinking) on Settings > Accounts & Models > Providers, and the
// provider rows' new lines. All eight languages.
declare module '../index' {
  interface AreaKeys {
    'picker3.provider': true;
    'picker3.model': true;
    'picker3.thinking': true;
    'picker3.signInModels': true;
    'picker3.followsAgent': true;
    'picker3.noModel': true;
    'picker3.notReady': true;
    'picker3.pending': true;
    'picker3.approve': true;
    'picker3.signIn': true;
    'picker3.linkTeam': true;
    'picker3.linkAssistants': true;
    'picker3.linkUsage': true;
    'picker3.useAsDefault': true;
    'picker3.addToggle': true;
  }
}

export const en = {
  'picker3.provider': 'Provider',
  'picker3.model': 'Model',
  'picker3.thinking': 'Thinking',
  'picker3.signInModels': 'Sign in to load models',
  'picker3.followsAgent': 'Each new session follows the agent it starts with',
  'picker3.noModel': 'A terminal has no model',
  'picker3.notReady': 'Not ready',
  'picker3.pending': 'New sessions start with the first agent in the list until this one is ready.',
  'picker3.approve': 'Approve',
  'picker3.signIn': 'Sign in',
  'picker3.linkTeam': 'Worker models: Team',
  'picker3.linkAssistants': 'Assistant model: Assistants',
  'picker3.linkUsage': 'Usage',
  'picker3.useAsDefault': 'Use as default for new sessions',
  'picker3.addToggle': 'Show or hide the add-an-agent tiles',
};
export const ko = {
  'picker3.provider': '프로바이더',
  'picker3.model': '모델',
  'picker3.thinking': '생각',
  'picker3.signInModels': '모델을 불러오려면 로그인하세요',
  'picker3.followsAgent': '새 세션은 시작할 때 쓴 에이전트를 따릅니다',
  'picker3.noModel': '터미널에는 모델이 없습니다',
  'picker3.notReady': '준비 안 됨',
  'picker3.pending': '이 에이전트가 준비될 때까지 새 세션은 목록의 첫 번째 에이전트로 시작합니다.',
  'picker3.approve': '승인',
  'picker3.signIn': '로그인',
  'picker3.linkTeam': '워커 모델: 팀',
  'picker3.linkAssistants': '비서 모델: 비서',
  'picker3.linkUsage': '사용량',
  'picker3.useAsDefault': '새 세션의 기본값으로 사용',
  'picker3.addToggle': '에이전트 추가 타일 보기·숨기기',
};
export const ja = {
  'picker3.provider': 'プロバイダー',
  'picker3.model': 'モデル',
  'picker3.thinking': '思考',
  'picker3.signInModels': 'モデルを読み込むにはログインしてください',
  'picker3.followsAgent': '新しいセッションは、開始時のエージェントに従います',
  'picker3.noModel': 'ターミナルにはモデルがありません',
  'picker3.notReady': '準備ができていません',
  'picker3.pending': 'このエージェントの準備ができるまで、新しいセッションは一覧の最初のエージェントで開始します。',
  'picker3.approve': '承認',
  'picker3.signIn': 'ログイン',
  'picker3.linkTeam': 'ワーカーのモデル：チーム',
  'picker3.linkAssistants': 'アシスタントのモデル：アシスタント',
  'picker3.linkUsage': '使用量',
  'picker3.useAsDefault': '新しいセッションのデフォルトにする',
  'picker3.addToggle': 'エージェント追加タイルの表示・非表示',
};
export const zhHans = {
  'picker3.provider': '提供方',
  'picker3.model': '模型',
  'picker3.thinking': '思考',
  'picker3.signInModels': '登录后加载模型',
  'picker3.followsAgent': '每个新会话都沿用其启动时所用的代理',
  'picker3.noModel': '终端没有模型',
  'picker3.notReady': '未就绪',
  'picker3.pending': '在此代理就绪之前，新会话会使用列表中的第一个代理启动。',
  'picker3.approve': '批准',
  'picker3.signIn': '登录',
  'picker3.linkTeam': '执行者模型：团队',
  'picker3.linkAssistants': '助理模型：助理',
  'picker3.linkUsage': '用量',
  'picker3.useAsDefault': '用作新会话的默认值',
  'picker3.addToggle': '显示或隐藏添加代理的图块',
};
export const zhHant = {
  'picker3.provider': '提供者',
  'picker3.model': '模型',
  'picker3.thinking': '思考',
  'picker3.signInModels': '登入後載入模型',
  'picker3.followsAgent': '每個新工作階段都沿用其啟動時所用的代理',
  'picker3.noModel': '終端沒有模型',
  'picker3.notReady': '尚未就緒',
  'picker3.pending': '在此代理就緒之前，新工作階段會使用清單中的第一個代理啟動。',
  'picker3.approve': '核准',
  'picker3.signIn': '登入',
  'picker3.linkTeam': '執行者模型：團隊',
  'picker3.linkAssistants': '助理模型：助理',
  'picker3.linkUsage': '用量',
  'picker3.useAsDefault': '用作新工作階段的預設值',
  'picker3.addToggle': '顯示或隱藏新增代理的圖磚',
};
export const es = {
  'picker3.provider': 'Proveedor',
  'picker3.model': 'Modelo',
  'picker3.thinking': 'Razonamiento',
  'picker3.signInModels': 'Inicia sesión para cargar los modelos',
  'picker3.followsAgent': 'Cada sesión nueva sigue al agente con el que empieza',
  'picker3.noModel': 'Un terminal no tiene modelo',
  'picker3.notReady': 'No está listo',
  'picker3.pending': 'Las sesiones nuevas empiezan con el primer agente de la lista hasta que este esté listo.',
  'picker3.approve': 'Aprobar',
  'picker3.signIn': 'Iniciar sesión',
  'picker3.linkTeam': 'Modelos de trabajadores: Equipo',
  'picker3.linkAssistants': 'Modelo del asistente: Asistentes',
  'picker3.linkUsage': 'Uso',
  'picker3.useAsDefault': 'Usar como predeterminado para sesiones nuevas',
  'picker3.addToggle': 'Mostrar u ocultar los mosaicos para añadir un agente',
};
export const fr = {
  'picker3.provider': 'Fournisseur',
  'picker3.model': 'Modèle',
  'picker3.thinking': 'Réflexion',
  'picker3.signInModels': 'Connectez-vous pour charger les modèles',
  'picker3.followsAgent': 'Chaque nouvelle session suit l’agent avec lequel elle démarre',
  'picker3.noModel': 'Un terminal n’a pas de modèle',
  'picker3.notReady': 'Pas prêt',
  'picker3.pending': 'Les nouvelles sessions démarrent avec le premier agent de la liste jusqu’à ce que celui-ci soit prêt.',
  'picker3.approve': 'Approuver',
  'picker3.signIn': 'Se connecter',
  'picker3.linkTeam': 'Modèles des exécutants : Équipe',
  'picker3.linkAssistants': 'Modèle de l’assistant : Assistants',
  'picker3.linkUsage': 'Utilisation',
  'picker3.useAsDefault': 'Utiliser par défaut pour les nouvelles sessions',
  'picker3.addToggle': 'Afficher ou masquer les vignettes d’ajout d’agent',
};
export const pt = {
  'picker3.provider': 'Provedor',
  'picker3.model': 'Modelo',
  'picker3.thinking': 'Raciocínio',
  'picker3.signInModels': 'Entre para carregar os modelos',
  'picker3.followsAgent': 'Cada nova sessão segue o agente com o qual começa',
  'picker3.noModel': 'Um terminal não tem modelo',
  'picker3.notReady': 'Não está pronto',
  'picker3.pending': 'As novas sessões começam com o primeiro agente da lista até que este esteja pronto.',
  'picker3.approve': 'Aprovar',
  'picker3.signIn': 'Entrar',
  'picker3.linkTeam': 'Modelos de executores: Equipe',
  'picker3.linkAssistants': 'Modelo do assistente: Assistentes',
  'picker3.linkUsage': 'Uso',
  'picker3.useAsDefault': 'Usar como padrão para novas sessões',
  'picker3.addToggle': 'Mostrar ou ocultar os blocos de adicionar agente',
};
