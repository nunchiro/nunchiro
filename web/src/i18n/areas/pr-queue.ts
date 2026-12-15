// The PR & Merge Queue view (pr/PrQueueView.tsx).
declare module '../index' {
  interface AreaKeys {
    'prQueue.title': true;
    'prQueue.refresh': true;
    'prQueue.close': true;
    'prQueue.on': true;
    'prQueue.off': true;
    'prQueue.settings': true;
    'prQueue.stored': true;
    'prQueue.liveOff': true;
    'prQueue.search': true;
    'prQueue.state': true;
    'prQueue.allStates': true;
    'prQueue.empty': true;
    'prQueue.noMatch': true;
    'prQueue.go': true;
    'prQueue.goOf': true;
    'prQueue.openOf': true;
  }
}
export const en = {
  'prQueue.title': 'Pull requests & merge queue',
  'prQueue.refresh': 'Refresh',
  'prQueue.close': 'Close pull requests',
  'prQueue.on': 'On',
  'prQueue.off': 'Off',
  'prQueue.settings': 'Git settings',
  'prQueue.stored': 'Nunchiro stores the auto-enqueue guard and the stale worktree age. Nothing acts on them yet.',
  'prQueue.liveOff': 'Live PR status is off. This list shows only what your sessions last saw.',
  'prQueue.search': 'Filter by title, repository or session',
  'prQueue.state': 'State',
  'prQueue.allStates': 'All states',
  'prQueue.empty': 'No pull requests yet. A pull request shows here after a session creates one.',
  'prQueue.noMatch': 'No pull request matches.',
  'prQueue.go': 'Go to session',
  'prQueue.goOf': 'Go to {name}, the session of {pr}',
  'prQueue.openOf': 'Open {pr} on GitHub',
};
export const ko = {
  'prQueue.title': '풀 리퀘스트와 머지 대기열',
  'prQueue.refresh': '새로 고침',
  'prQueue.close': '풀 리퀘스트 닫기',
  'prQueue.on': '켜짐',
  'prQueue.off': '꺼짐',
  'prQueue.settings': 'Git 설정',
  'prQueue.stored': 'Nunchiro는 자동 대기열 가드와 오래된 작업 트리 보관 기간을 저장만 합니다. 아직 이 값으로 동작하는 것은 없습니다.',
  'prQueue.liveOff': '실시간 PR 상태가 꺼져 있습니다. 이 목록은 세션이 마지막으로 본 내용만 보여 줍니다.',
  'prQueue.search': '제목, 저장소, 세션으로 거르기',
  'prQueue.state': '상태',
  'prQueue.allStates': '모든 상태',
  'prQueue.empty': '아직 풀 리퀘스트가 없습니다. 세션이 만들면 여기에 표시됩니다.',
  'prQueue.noMatch': '일치하는 풀 리퀘스트가 없습니다.',
  'prQueue.go': '세션으로 이동',
  'prQueue.goOf': '{pr}의 세션 {name}(으)로 이동',
  'prQueue.openOf': 'GitHub에서 {pr} 열기',
};
export const ja = {
  'prQueue.title': 'プルリクエストとマージキュー',
  'prQueue.refresh': '更新',
  'prQueue.close': 'プルリクエストを閉じる',
  'prQueue.on': 'オン',
  'prQueue.off': 'オフ',
  'prQueue.settings': 'Git の設定',
  'prQueue.stored': 'Nunchiro は自動エンキューのガードと古い作業ツリーの保持期間を保存します。まだこれらに基づく動作はありません。',
  'prQueue.liveOff': 'PR のライブ状態はオフです。この一覧にはセッションが最後に確認した内容だけが表示されます。',
  'prQueue.search': 'タイトル、リポジトリ、セッションで絞り込み',
  'prQueue.state': '状態',
  'prQueue.allStates': 'すべての状態',
  'prQueue.empty': 'プルリクエストはまだありません。セッションが作成するとここに表示されます。',
  'prQueue.noMatch': '一致するプルリクエストはありません。',
  'prQueue.go': 'セッションへ移動',
  'prQueue.goOf': '{pr} のセッション {name} へ移動',
  'prQueue.openOf': 'GitHub で {pr} を開く',
};
export const zhHans = {
  'prQueue.title': '拉取请求与合并队列',
  'prQueue.refresh': '刷新',
  'prQueue.close': '关闭拉取请求',
  'prQueue.on': '开',
  'prQueue.off': '关',
  'prQueue.settings': 'Git 设置',
  'prQueue.stored': 'Nunchiro 会存储自动入队保护和过期工作树保留时间。目前还没有任何功能据此执行。',
  'prQueue.liveOff': '实时 PR 状态已关闭。此列表只显示你的会话最后看到的内容。',
  'prQueue.search': '按标题、仓库或会话筛选',
  'prQueue.state': '状态',
  'prQueue.allStates': '所有状态',
  'prQueue.empty': '还没有拉取请求。会话创建后会显示在这里。',
  'prQueue.noMatch': '没有匹配的拉取请求。',
  'prQueue.go': '转到会话',
  'prQueue.goOf': '转到 {pr} 的会话 {name}',
  'prQueue.openOf': '在 GitHub 上打开 {pr}',
};
export const zhHant = {
  'prQueue.title': '提取要求與合併佇列',
  'prQueue.refresh': '重新整理',
  'prQueue.close': '關閉提取要求',
  'prQueue.on': '開',
  'prQueue.off': '關',
  'prQueue.settings': 'Git 設定',
  'prQueue.stored': 'Nunchiro 會儲存自動排入佇列保護與過期工作樹保留時間。目前尚無任何功能依此執行。',
  'prQueue.liveOff': '即時 PR 狀態已關閉。此清單只顯示你的工作階段最後看到的內容。',
  'prQueue.search': '依標題、儲存庫或工作階段篩選',
  'prQueue.state': '狀態',
  'prQueue.allStates': '所有狀態',
  'prQueue.empty': '尚無提取要求。工作階段建立後會顯示在這裡。',
  'prQueue.noMatch': '沒有符合的提取要求。',
  'prQueue.go': '前往工作階段',
  'prQueue.goOf': '前往 {pr} 的工作階段 {name}',
  'prQueue.openOf': '在 GitHub 上開啟 {pr}',
};
export const es = {
  'prQueue.title': 'Pull requests y cola de fusión',
  'prQueue.refresh': 'Actualizar',
  'prQueue.close': 'Cerrar pull requests',
  'prQueue.on': 'Activado',
  'prQueue.off': 'Desactivado',
  'prQueue.settings': 'Ajustes de Git',
  'prQueue.stored': 'Nunchiro guarda la protección de encolado automático y la antigüedad de los worktrees. Aún nada actúa según ellos.',
  'prQueue.liveOff': 'El estado de PR en vivo está desactivado. Esta lista muestra solo lo último que vieron tus sesiones.',
  'prQueue.search': 'Filtrar por título, repositorio o sesión',
  'prQueue.state': 'Estado',
  'prQueue.allStates': 'Todos los estados',
  'prQueue.empty': 'Aún no hay pull requests. Aparecen aquí cuando una sesión crea uno.',
  'prQueue.noMatch': 'Ningún pull request coincide.',
  'prQueue.go': 'Ir a la sesión',
  'prQueue.goOf': 'Ir a {name}, la sesión de {pr}',
  'prQueue.openOf': 'Abrir {pr} en GitHub',
};
export const fr = {
  'prQueue.title': 'Pull requests et file de fusion',
  'prQueue.refresh': 'Actualiser',
  'prQueue.close': 'Fermer les pull requests',
  'prQueue.on': 'Activé',
  'prQueue.off': 'Désactivé',
  'prQueue.settings': 'Réglages Git',
  'prQueue.stored': 'Nunchiro enregistre la garde de mise en file automatique et l’âge des worktrees. Rien n’agit encore sur ces valeurs.',
  'prQueue.liveOff': 'L’état des PR en direct est désactivé. Cette liste montre seulement ce que vos sessions ont vu en dernier.',
  'prQueue.search': 'Filtrer par titre, dépôt ou session',
  'prQueue.state': 'État',
  'prQueue.allStates': 'Tous les états',
  'prQueue.empty': 'Pas encore de pull request. Elle apparaît ici quand une session en crée une.',
  'prQueue.noMatch': 'Aucune pull request ne correspond.',
  'prQueue.go': 'Aller à la session',
  'prQueue.goOf': 'Aller à {name}, la session de {pr}',
  'prQueue.openOf': 'Ouvrir {pr} sur GitHub',
};
export const pt = {
  'prQueue.title': 'Pull requests e fila de merge',
  'prQueue.refresh': 'Atualizar',
  'prQueue.close': 'Fechar pull requests',
  'prQueue.on': 'Ligado',
  'prQueue.off': 'Desligado',
  'prQueue.settings': 'Configurações do Git',
  'prQueue.stored': 'O Nunchiro armazena a proteção de enfileiramento automático e a idade dos worktrees. Nada age sobre eles ainda.',
  'prQueue.liveOff': 'O status de PR ao vivo está desligado. Esta lista mostra apenas o que suas sessões viram por último.',
  'prQueue.search': 'Filtrar por título, repositório ou sessão',
  'prQueue.state': 'Estado',
  'prQueue.allStates': 'Todos os estados',
  'prQueue.empty': 'Nenhum pull request ainda. Ele aparece aqui quando uma sessão cria um.',
  'prQueue.noMatch': 'Nenhum pull request corresponde.',
  'prQueue.go': 'Ir para a sessão',
  'prQueue.goOf': 'Ir para {name}, a sessão de {pr}',
  'prQueue.openOf': 'Abrir {pr} no GitHub',
};
