// The four add steps of a listed agent and its cost words (settings/accounts/steps.tsx); mockup
// docs/design/agent-kinds-m7/index.html, sections 3 and 11.
declare module '../index' {
  interface AreaKeys {
    'providersSteps.cost': true;
    'providersSteps.checked': true;
    'providersSteps.plans': true;
    'providersSteps.notChecked': true;
    'providersSteps.install': true;
    'providersSteps.installNote': true;
    'providersSteps.openTab': true;
    'providersSteps.copy': true;
    'providersSteps.copied': true;
    'providersSteps.guide': true;
    'providersSteps.notFound': true;
    'providersSteps.approve': true;
    'providersSteps.approveFirst': true;
    'providersSteps.noVars': true;
    'providersSteps.approveButton': true;
    'providersSteps.change': true;
    'providersSteps.signIn': true;
    'providersSteps.signInWith': true;
    'providersSteps.signInAny': true;
    'providersSteps.test': true;
    'providersSteps.testWhat': true;
    'providersSteps.terminalOnly': true;
    'providersSteps.word.free_plan': true;
    'providersSteps.word.free_limited': true;
    'providersSteps.word.free_models': true;
    'providersSteps.word.own_model': true;
    'providersSteps.word.paid_plan': true;
    'providersSteps.word.paid_key': true;
    'providersSteps.word.unknown': true;
  }
}

export const en = {
  'providersSteps.cost': 'Cost',
  'providersSteps.checked': 'Checked {date}',
  'providersSteps.plans': '{service} plans',
  'providersSteps.notChecked': 'Cost not checked',
  'providersSteps.install': 'Install',
  'providersSteps.installNote': 'Nunchiro opens a terminal tab with this command typed. You press Return.',
  'providersSteps.openTab': 'Open in a terminal tab',
  'providersSteps.copy': 'Copy',
  'providersSteps.copied': 'Copied',
  'providersSteps.guide': 'Install guide',
  'providersSteps.notFound': 'Not found yet. This checks again when you come back to the window.',
  'providersSteps.approve': 'Approve',
  'providersSteps.approveFirst': 'After it is installed, you read the exact command Nunchiro will run and approve it.',
  'providersSteps.noVars': 'no variables',
  'providersSteps.approveButton': 'Approve',
  'providersSteps.change': 'Change',
  'providersSteps.signIn': 'Sign in',
  'providersSteps.signInWith': 'With your {service} account, on its row once approved.',
  'providersSteps.signInAny': 'On its row once approved.',
  'providersSteps.test': 'Test',
  'providersSteps.testWhat': 'One short message, to see that it answers.',
  'providersSteps.terminalOnly': 'Terminal only: Nunchiro cannot tell when it finishes, so there is no test.',
  'providersSteps.word.free_plan': 'Free plan works',
  'providersSteps.word.free_limited': 'Free plan, limited',
  'providersSteps.word.free_models': 'Free models',
  'providersSteps.word.own_model': 'Your own model',
  'providersSteps.word.paid_plan': 'Paid plan',
  'providersSteps.word.paid_key': 'Paid key',
  'providersSteps.word.unknown': 'Cost not checked',
};

export const ko = {
  'providersSteps.cost': '비용',
  'providersSteps.checked': '{date} 확인함',
  'providersSteps.plans': '{service} 요금제',
  'providersSteps.notChecked': '비용 확인 안 함',
  'providersSteps.install': '설치',
  'providersSteps.installNote': 'Nunchiro가 이 명령을 입력한 터미널 탭을 엽니다. Return은 내가 누릅니다.',
  'providersSteps.openTab': '터미널 탭에서 열기',
  'providersSteps.copy': '복사',
  'providersSteps.copied': '복사됨',
  'providersSteps.guide': '설치 안내',
  'providersSteps.notFound': '아직 찾지 못했습니다. 창으로 돌아오면 다시 확인합니다.',
  'providersSteps.approve': '승인',
  'providersSteps.approveFirst': '설치한 뒤 Nunchiro가 실행할 정확한 명령을 읽고 승인합니다.',
  'providersSteps.noVars': '변수 없음',
  'providersSteps.approveButton': '승인',
  'providersSteps.change': '변경',
  'providersSteps.signIn': '로그인',
  'providersSteps.signInWith': '승인하면 그 행에서 {service} 계정으로.',
  'providersSteps.signInAny': '승인하면 그 행에서.',
  'providersSteps.test': '테스트',
  'providersSteps.testWhat': '답하는지 보려고 짧은 메시지 하나를 보냅니다.',
  'providersSteps.terminalOnly': '터미널 전용: Nunchiro가 끝나는 시점을 알 수 없어 테스트가 없습니다.',
  'providersSteps.word.free_plan': '무료 요금제 가능',
  'providersSteps.word.free_limited': '무료 요금제, 제한 있음',
  'providersSteps.word.free_models': '무료 모델',
  'providersSteps.word.own_model': '내 모델',
  'providersSteps.word.paid_plan': '유료 요금제',
  'providersSteps.word.paid_key': '유료 키',
  'providersSteps.word.unknown': '비용 확인 안 함',
};

export const ja = {
  'providersSteps.cost': '費用',
  'providersSteps.checked': '{date} に確認',
  'providersSteps.plans': '{service} のプラン',
  'providersSteps.notChecked': '費用は未確認',
  'providersSteps.install': 'インストール',
  'providersSteps.installNote': 'Nunchiro がこのコマンドを入力した状態でターミナルのタブを開きます。Return を押してください。',
  'providersSteps.openTab': 'ターミナルのタブで開く',
  'providersSteps.copy': 'コピー',
  'providersSteps.copied': 'コピーしました',
  'providersSteps.guide': 'インストールガイド',
  'providersSteps.notFound': 'まだ見つかりません。ウィンドウに戻ると再確認します。',
  'providersSteps.approve': '承認',
  'providersSteps.approveFirst': 'インストール後、Nunchiro が実行するコマンドをそのまま読んで承認します。',
  'providersSteps.noVars': '変数なし',
  'providersSteps.approveButton': '承認',
  'providersSteps.change': '変更',
  'providersSteps.signIn': 'ログイン',
  'providersSteps.signInWith': '承認後、その行で {service} アカウントを使ってログインします。',
  'providersSteps.signInAny': '承認後、その行でログインします。',
  'providersSteps.test': 'テスト',
  'providersSteps.testWhat': '応答するかを確認するための短いメッセージ 1 通。',
  'providersSteps.terminalOnly': 'ターミナルのみ：Nunchiro は終了を判別できないため、テストはありません。',
  'providersSteps.word.free_plan': '無料プランで使える',
  'providersSteps.word.free_limited': '無料プラン（制限あり）',
  'providersSteps.word.free_models': '無料モデル',
  'providersSteps.word.own_model': '自分のモデル',
  'providersSteps.word.paid_plan': '有料プラン',
  'providersSteps.word.paid_key': '有料キー',
  'providersSteps.word.unknown': '費用は未確認',
};

export const zhHans = {
  'providersSteps.cost': '费用',
  'providersSteps.checked': '检查于 {date}',
  'providersSteps.plans': '{service} 套餐',
  'providersSteps.notChecked': '费用未检查',
  'providersSteps.install': '安装',
  'providersSteps.installNote': 'Nunchiro 会打开一个终端选项卡并输入此命令。由你按下 Return。',
  'providersSteps.openTab': '在终端选项卡中打开',
  'providersSteps.copy': '复制',
  'providersSteps.copied': '已复制',
  'providersSteps.guide': '安装指南',
  'providersSteps.notFound': '尚未找到。你回到窗口时会再次检查。',
  'providersSteps.approve': '批准',
  'providersSteps.approveFirst': '安装后，你会阅读 Nunchiro 将要运行的确切命令并批准它。',
  'providersSteps.noVars': '无变量',
  'providersSteps.approveButton': '批准',
  'providersSteps.change': '更改',
  'providersSteps.signIn': '登录',
  'providersSteps.signInWith': '批准后，在它那一行用你的 {service} 账户登录。',
  'providersSteps.signInAny': '批准后，在它那一行登录。',
  'providersSteps.test': '测试',
  'providersSteps.testWhat': '发送一条简短消息，看它是否回应。',
  'providersSteps.terminalOnly': '仅终端：Nunchiro 无法判断它何时完成，因此没有测试。',
  'providersSteps.word.free_plan': '免费套餐可用',
  'providersSteps.word.free_limited': '免费套餐，有限制',
  'providersSteps.word.free_models': '免费模型',
  'providersSteps.word.own_model': '你自己的模型',
  'providersSteps.word.paid_plan': '付费套餐',
  'providersSteps.word.paid_key': '付费密钥',
  'providersSteps.word.unknown': '费用未检查',
};

export const zhHant = {
  'providersSteps.cost': '費用',
  'providersSteps.checked': '{date} 已確認',
  'providersSteps.plans': '{service} 方案',
  'providersSteps.notChecked': '費用未確認',
  'providersSteps.install': '安裝',
  'providersSteps.installNote': 'Nunchiro 會開啟終端選項卡並輸入好此指令。由你按下 Return。',
  'providersSteps.openTab': '在終端選項卡中開啟',
  'providersSteps.copy': '複製',
  'providersSteps.copied': '已複製',
  'providersSteps.guide': '安裝指南',
  'providersSteps.notFound': '還沒找到。你回到此視窗時會再次檢查。',
  'providersSteps.approve': '核准',
  'providersSteps.approveFirst': '安裝後，你會讀到 Nunchiro 將執行的確切指令並予以核准。',
  'providersSteps.noVars': '無變數',
  'providersSteps.approveButton': '核准',
  'providersSteps.change': '變更',
  'providersSteps.signIn': '登入',
  'providersSteps.signInWith': '核准後，在它那一列以你的 {service} 帳戶登入。',
  'providersSteps.signInAny': '核准後在它那一列登入。',
  'providersSteps.test': '測試',
  'providersSteps.testWhat': '傳送一則簡短訊息，確認它會回答。',
  'providersSteps.terminalOnly': '僅限終端：Nunchiro 無法判斷它何時完成，因此沒有測試。',
  'providersSteps.word.free_plan': '免費方案可用',
  'providersSteps.word.free_limited': '免費方案，有限制',
  'providersSteps.word.free_models': '免費模型',
  'providersSteps.word.own_model': '你自己的模型',
  'providersSteps.word.paid_plan': '付費方案',
  'providersSteps.word.paid_key': '付費金鑰',
  'providersSteps.word.unknown': '費用未確認',
};

export const es = {
  'providersSteps.cost': 'Coste',
  'providersSteps.checked': 'Comprobado el {date}',
  'providersSteps.plans': 'Planes de {service}',
  'providersSteps.notChecked': 'Coste sin comprobar',
  'providersSteps.install': 'Instalar',
  'providersSteps.installNote': 'Nunchiro abre una pestaña de terminal con este comando escrito. Tú pulsas Retorno.',
  'providersSteps.openTab': 'Abrir en una pestaña de terminal',
  'providersSteps.copy': 'Copiar',
  'providersSteps.copied': 'Copiado',
  'providersSteps.guide': 'Guía de instalación',
  'providersSteps.notFound': 'Aún no se encuentra. Se vuelve a comprobar cuando vuelvas a la ventana.',
  'providersSteps.approve': 'Aprobar',
  'providersSteps.approveFirst': 'Cuando esté instalado, lees el comando exacto que ejecutará Nunchiro y lo apruebas.',
  'providersSteps.noVars': 'sin variables',
  'providersSteps.approveButton': 'Aprobar',
  'providersSteps.change': 'Cambiar',
  'providersSteps.signIn': 'Iniciar sesión',
  'providersSteps.signInWith': 'Con tu cuenta de {service}, en su fila una vez aprobado.',
  'providersSteps.signInAny': 'En su fila una vez aprobado.',
  'providersSteps.test': 'Probar',
  'providersSteps.testWhat': 'Un mensaje corto, para ver que responde.',
  'providersSteps.terminalOnly': 'Solo terminal: Nunchiro no puede saber cuándo termina, así que no hay prueba.',
  'providersSteps.word.free_plan': 'Funciona con el plan gratuito',
  'providersSteps.word.free_limited': 'Plan gratuito, limitado',
  'providersSteps.word.free_models': 'Modelos gratuitos',
  'providersSteps.word.own_model': 'Tu propio modelo',
  'providersSteps.word.paid_plan': 'Plan de pago',
  'providersSteps.word.paid_key': 'Clave de pago',
  'providersSteps.word.unknown': 'Coste sin comprobar',
};

export const fr = {
  'providersSteps.cost': 'Coût',
  'providersSteps.checked': 'Vérifié le {date}',
  'providersSteps.plans': 'Forfaits {service}',
  'providersSteps.notChecked': 'Coût non vérifié',
  'providersSteps.install': 'Installer',
  'providersSteps.installNote': 'Nunchiro ouvre un onglet de terminal avec cette commande déjà tapée. Vous appuyez sur Entrée.',
  'providersSteps.openTab': 'Ouvrir dans un onglet de terminal',
  'providersSteps.copy': 'Copier',
  'providersSteps.copied': 'Copié',
  'providersSteps.guide': 'Guide d’installation',
  'providersSteps.notFound': 'Pas encore trouvé. La vérification se refait quand vous revenez à la fenêtre.',
  'providersSteps.approve': 'Approuver',
  'providersSteps.approveFirst': 'Une fois installé, vous lisez la commande exacte que Nunchiro exécutera et vous l’approuvez.',
  'providersSteps.noVars': 'aucune variable',
  'providersSteps.approveButton': 'Approuver',
  'providersSteps.change': 'Changer',
  'providersSteps.signIn': 'Se connecter',
  'providersSteps.signInWith': 'Avec votre compte {service}, sur sa ligne une fois approuvé.',
  'providersSteps.signInAny': 'Sur sa ligne une fois approuvé.',
  'providersSteps.test': 'Tester',
  'providersSteps.testWhat': 'Un court message, pour voir qu’il répond.',
  'providersSteps.terminalOnly': 'Terminal seulement : Nunchiro ne peut pas savoir quand il termine, il n’y a donc pas de test.',
  'providersSteps.word.free_plan': 'Le forfait gratuit fonctionne',
  'providersSteps.word.free_limited': 'Forfait gratuit, limité',
  'providersSteps.word.free_models': 'Modèles gratuits',
  'providersSteps.word.own_model': 'Votre propre modèle',
  'providersSteps.word.paid_plan': 'Forfait payant',
  'providersSteps.word.paid_key': 'Clé payante',
  'providersSteps.word.unknown': 'Coût non vérifié',
};

export const pt = {
  'providersSteps.cost': 'Custo',
  'providersSteps.checked': 'Verificado em {date}',
  'providersSteps.plans': 'Planos do {service}',
  'providersSteps.notChecked': 'Custo não verificado',
  'providersSteps.install': 'Instalar',
  'providersSteps.installNote': 'O Nunchiro abre uma aba de terminal com este comando digitado. Você pressiona Return.',
  'providersSteps.openTab': 'Abrir em uma aba de terminal',
  'providersSteps.copy': 'Copiar',
  'providersSteps.copied': 'Copiado',
  'providersSteps.guide': 'Guia de instalação',
  'providersSteps.notFound': 'Ainda não encontrado. Isto verifica de novo quando você volta à janela.',
  'providersSteps.approve': 'Aprovar',
  'providersSteps.approveFirst': 'Depois da instalação, você lê o comando exato que o Nunchiro vai executar e o aprova.',
  'providersSteps.noVars': 'sem variáveis',
  'providersSteps.approveButton': 'Aprovar',
  'providersSteps.change': 'Alterar',
  'providersSteps.signIn': 'Entrar',
  'providersSteps.signInWith': 'Com sua conta do {service}, na linha dele depois de aprovado.',
  'providersSteps.signInAny': 'Na linha dele depois de aprovado.',
  'providersSteps.test': 'Testar',
  'providersSteps.testWhat': 'Uma mensagem curta, para ver se ele responde.',
  'providersSteps.terminalOnly': 'Só terminal: o Nunchiro não consegue saber quando ele termina, então não há teste.',
  'providersSteps.word.free_plan': 'Plano gratuito funciona',
  'providersSteps.word.free_limited': 'Plano gratuito, limitado',
  'providersSteps.word.free_models': 'Modelos gratuitos',
  'providersSteps.word.own_model': 'Seu próprio modelo',
  'providersSteps.word.paid_plan': 'Plano pago',
  'providersSteps.word.paid_key': 'Chave paga',
  'providersSteps.word.unknown': 'Custo não verificado',
};
