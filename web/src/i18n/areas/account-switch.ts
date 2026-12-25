// Ticket 451: the status bar's account switch (chrome/AccountSwitch.tsx).
declare module '../index' {
  interface AreaKeys {
    'accountSwitch.chip': true;
    'accountSwitch.tip': true;
    'accountSwitch.menu': true;
    'accountSwitch.done': true;
    'accountSwitch.failed': true;
    'accountSwitch.foot': true;
    'accountSwitch.manage': true;
    'accountSwitch.thisSession': true;
    'accountSwitch.continueOn': true;
    'accountSwitch.continued': true;
    'accountSwitch.notContinued': true;
    'accountSwitch.startsOn': true;
    'accountSwitch.continueSub': true;
    'accountSwitch.waitsTurn': true;
    'accountSwitch.nearTitle': true;
    'accountSwitch.nearText': true;
    'accountSwitch.nextUsed': true;
    'accountSwitch.resets': true;
    'accountSwitch.startOn': true;
    'accountSwitch.continueTab': true;
    'accountSwitch.allTitle': true;
    'accountSwitch.allText': true;
    'accountSwitch.close': true;
    'accountSwitch.leadsAny': true;
    'accountSwitch.leadsAnySub': true;
    'accountSwitch.clickOnly': true;
    'accountSwitch.notContinuedBack': true;
    'accountSwitch.nearAt': true;
    'accountSwitch.nearAtOption': true;
  }
}

export const en = {
  'accountSwitch.chip': "{name} account for new sessions: {label}",
  'accountSwitch.tip': "Switch the {name} account for new sessions",
  'accountSwitch.menu': "{name} account for new sessions",
  'accountSwitch.done': "New {name} sessions start on {label}. Running sessions keep theirs.",
  'accountSwitch.failed': "The account was not changed: {error}",
  'accountSwitch.foot': "Every new session starts on the checked account: yours, your leads', their workers' and reviewers'. Running sessions keep theirs. A project set to its own account in Settings > Projects, on the page of the project, keeps it.",
  'accountSwitch.manage': "Manage accounts…",
  'accountSwitch.thisSession': "This session runs on {label}",
  'accountSwitch.continueOn': "Continue this session on {label}",
  'accountSwitch.continued': "The session continues on {label}. Its first turn there reads the whole conversation again.",
  'accountSwitch.notContinued': "The session was not continued: {error}",
  // Ticket 1126 (English only until release; other languages fall back to these).
  'accountSwitch.startsOn': "New {name} sessions start on",
  'accountSwitch.continueSub': "Ends “{session}” and opens the same conversation on {label} in this tab. Its first turn there reads the whole conversation again.",
  'accountSwitch.waitsTurn': "Waits for this turn to end.",
  'accountSwitch.nearTitle': "{label} has used {pct}% of its week",
  'accountSwitch.nearText': "New {name} sessions still start on {label}.",
  'accountSwitch.nextUsed': "{label} has used {pct}% of its week.",
  'accountSwitch.resets': "{label} resets {when}.",
  'accountSwitch.startOn': "Start new sessions on {label}",
  'accountSwitch.continueTab': "Continue “{session}” on {label}",
  'accountSwitch.allTitle': "Every {name} account has used {pct}% of its week",
  'accountSwitch.allText': "New sessions stay on {label} (week {pct}%). Nothing switches until an account resets. First reset: {first}, {when}.",
  'accountSwitch.close': "Close",
  'accountSwitch.leadsAny': "Leads may use any of my accounts",
  'accountSwitch.clickOnly': "{name} switches only when you click: its usage numbers come from its own sessions.",
  'accountSwitch.notContinuedBack': "The session was not continued: {error}. It reopened on the account it ran on.",
  'accountSwitch.nearAt': "Show the limit card when the checked account has used",
  'accountSwitch.nearAtOption': "{pct}% of its week",
  'accountSwitch.leadsAnySub': "Off by default. A team lead may start sessions on any of your accounts and move itself; each start says so in its room. Workers and reviewers stay on yours.",
};

export const ko = {
  'accountSwitch.chip': "새 세션의 {name} 계정: {label}",
  'accountSwitch.tip': "새 세션의 {name} 계정 바꾸기",
  'accountSwitch.menu': "새 세션의 {name} 계정",
  'accountSwitch.done': "새 {name} 세션은 {label} 계정으로 시작합니다. 실행 중인 세션은 그대로입니다.",
  'accountSwitch.failed': "계정을 바꾸지 못했습니다: {error}",
  'accountSwitch.manage': "계정 관리…",
  'accountSwitch.thisSession': "이 세션의 계정: {label}",
  'accountSwitch.continueOn': "이 세션을 {label} 계정으로 이어가기",
  'accountSwitch.continued': "세션을 {label} 계정으로 이어갑니다. 그 계정의 첫 턴은 대화 전체를 다시 읽습니다.",
  'accountSwitch.notContinued': "세션을 이어가지 못했습니다: {error}",
  'accountSwitch.foot': '새 세션은 모두 체크한 계정으로 시작합니다: 내 세션, 리더의 세션, 그 워커와 검토자의 세션까지. 실행 중인 세션은 그대로입니다. 설정 > 프로젝트의 프로젝트 페이지에서 자체 계정을 정한 프로젝트는 그 계정을 유지합니다.',
  'accountSwitch.startsOn': '새 {name} 세션의 시작 계정',
  'accountSwitch.continueSub': '“{session}”을(를) 끝내고 이 탭에서 같은 대화를 {label} 계정으로 엽니다. 그 계정의 첫 턴은 대화 전체를 다시 읽습니다.',
  'accountSwitch.waitsTurn': '이 턴이 끝날 때까지 기다립니다.',
  'accountSwitch.nearTitle': '{label} 계정이 이번 주 한도의 {pct}%를 썼습니다',
  'accountSwitch.nearText': '새 {name} 세션은 계속 {label} 계정으로 시작합니다.',
  'accountSwitch.nextUsed': '{label} 계정이 이번 주 한도의 {pct}%를 썼습니다.',
  'accountSwitch.resets': '{label} 계정은 {when} 초기화됩니다.',
  'accountSwitch.startOn': '새 세션을 {label} 계정으로 시작',
  'accountSwitch.continueTab': '“{session}”을(를) {label} 계정으로 계속',
  'accountSwitch.allTitle': '모든 {name} 계정이 이번 주 한도의 {pct}%를 썼습니다',
  'accountSwitch.allText': '새 세션은 {label} 계정에 그대로 둡니다(이번 주 {pct}%). 계정 하나가 초기화될 때까지 아무것도 바뀌지 않습니다. 첫 초기화: {first}, {when}.',
  'accountSwitch.close': '닫기',
  'accountSwitch.leadsAny': '리더가 내 계정을 아무거나 쓸 수 있음',
  'accountSwitch.clickOnly': '{name}은(는) 클릭할 때만 바뀝니다: 사용량 수치는 자체 세션에서 옵니다.',
  'accountSwitch.notContinuedBack': '세션을 이어가지 못했습니다: {error}. 원래 실행하던 계정으로 다시 열었습니다.',
  'accountSwitch.nearAt': '체크한 계정의 사용량이 다음에 이르면 한도 카드 표시',
  'accountSwitch.nearAtOption': '이번 주 한도의 {pct}%',
  'accountSwitch.leadsAnySub': '기본값은 꺼짐입니다. 팀 리더가 내 계정 중 아무 계정으로나 세션을 시작하고 자신도 옮길 수 있습니다. 시작할 때마다 대화방에 알립니다. 워커와 검토자는 내 계정에 남습니다.',
};

export const ja = {
  'accountSwitch.chip': "新しいセッションの {name} アカウント：{label}",
  'accountSwitch.tip': "新しいセッションの {name} アカウントを切り替える",
  'accountSwitch.menu': "新しいセッションの {name} アカウント",
  'accountSwitch.done': "新しい {name} セッションは {label} で始まります。実行中のセッションはそのままです。",
  'accountSwitch.failed': "アカウントを変更できませんでした：{error}",
  'accountSwitch.manage': "アカウントを管理…",
  'accountSwitch.thisSession': "このセッションのアカウント：{label}",
  'accountSwitch.continueOn': "このセッションを {label} で続ける",
  'accountSwitch.continued': "セッションを {label} で続けます。そのアカウントの最初のターンは会話全体を読み直します。",
  'accountSwitch.notContinued': "セッションを続けられませんでした：{error}",
  'accountSwitch.foot': '新しいセッションはすべてチェックしたアカウントで始まります：あなた、リーダー、そのワーカーとレビュアーのセッションです。実行中のセッションは今のアカウントのままです。設定 > プロジェクトにあるそのプロジェクトのページで専用のアカウントにしたプロジェクトはそのアカウントを使います。',
  'accountSwitch.startsOn': '新しい {name} セッションの開始アカウント',
  'accountSwitch.continueSub': '「{session}」を終了し、このタブで同じ会話を {label} で開きます。そこでの最初のターンは会話全体をもう一度読み込みます。',
  'accountSwitch.waitsTurn': 'このターンが終わるのを待ちます。',
  'accountSwitch.nearTitle': '{label} は今週の {pct}% を使用しました',
  'accountSwitch.nearText': '新しい {name} セッションは引き続き {label} で始まります。',
  'accountSwitch.nextUsed': '{label} は今週の {pct}% を使用しました。',
  'accountSwitch.resets': '{label} は {when} にリセットされます。',
  'accountSwitch.startOn': '新しいセッションを {label} で開始',
  'accountSwitch.continueTab': '「{session}」を {label} で続ける',
  'accountSwitch.allTitle': 'すべての {name} アカウントが今週の {pct}% を使用しました',
  'accountSwitch.allText': '新しいセッションは {label}（今週 {pct}%）のままです。いずれかのアカウントがリセットされるまで切り替わりません。最初のリセット：{first}、{when}。',
  'accountSwitch.close': '閉じる',
  'accountSwitch.leadsAny': 'リーダーが私のどのアカウントも使えるようにする',
  'accountSwitch.clickOnly': '{name} はクリックしたときだけ切り替わります。使用量の数値はそのアカウント自身のセッションから取得されます。',
  'accountSwitch.notContinuedBack': 'セッションは続けられませんでした：{error}。元のアカウントで開き直しました。',
  'accountSwitch.nearAt': 'チェックしたアカウントの使用量がこの値になったら上限カードを表示',
  'accountSwitch.nearAtOption': '今週の {pct}%',
  'accountSwitch.leadsAnySub': 'デフォルトはオフ。チームのリーダーがあなたのどのアカウントでもセッションを開始し、自身も移動できます。開始するたびにそのルームで知らせます。ワーカーとレビュアーはあなたのアカウントのままです。',
};

export const zhHans = {
  'accountSwitch.chip': "新会话的 {name} 账户：{label}",
  'accountSwitch.tip': "切换新会话的 {name} 账户",
  'accountSwitch.menu': "新会话的 {name} 账户",
  'accountSwitch.done': "新的 {name} 会话将使用 {label}。正在运行的会话保持不变。",
  'accountSwitch.failed': "未能更改账户：{error}",
  'accountSwitch.manage': "管理账户…",
  'accountSwitch.thisSession': "此会话使用的账户：{label}",
  'accountSwitch.continueOn': "在 {label} 上继续此会话",
  'accountSwitch.continued': "会话将在 {label} 上继续。该账户的第一轮会重新读取整个对话。",
  'accountSwitch.notContinued': "未能继续会话：{error}",
  'accountSwitch.foot': '每个新会话都使用勾选的账户：你的、你的负责人的，以及它们的执行者和审查者的。正在运行的会话保持不变。在“设置 > 项目”中该项目的页面上设为使用自己账户的项目会保留其账户。',
  'accountSwitch.startsOn': '新的 {name} 会话使用',
  'accountSwitch.continueSub': '结束“{session}”，并在此选项卡中以 {label} 打开同一对话。在该账户上的第一轮会重新读取整个对话。',
  'accountSwitch.waitsTurn': '等待这一轮结束。',
  'accountSwitch.nearTitle': '{label} 已用掉本周的 {pct}%',
  'accountSwitch.nearText': '新的 {name} 会话仍使用 {label}。',
  'accountSwitch.nextUsed': '{label} 已用掉本周的 {pct}%。',
  'accountSwitch.resets': '{label} 将于 {when} 重置。',
  'accountSwitch.startOn': '新会话改用 {label}',
  'accountSwitch.continueTab': '以 {label} 继续“{session}”',
  'accountSwitch.allTitle': '所有 {name} 账户都已用掉本周的 {pct}%',
  'accountSwitch.allText': '新会话仍使用 {label}（本周 {pct}%）。在某个账户重置前不会切换。最先重置：{first}，{when}。',
  'accountSwitch.close': '关闭',
  'accountSwitch.leadsAny': '负责人可以使用我的任一账户',
  'accountSwitch.clickOnly': '{name} 只在你点击时切换：它的用量数字来自它自己的会话。',
  'accountSwitch.notContinuedBack': '未能继续会话：{error}。已在原来运行的账户上重新打开。',
  'accountSwitch.nearAt': '勾选的账户用量达到以下比例时显示上限卡片',
  'accountSwitch.nearAtOption': '本周的 {pct}%',
  'accountSwitch.leadsAnySub': '默认关闭。团队负责人可以在你的任一账户上启动会话并切换自己的账户；每次启动都会在其聊天室中说明。执行者和审查者仍使用你的账户。',
};

export const zhHant = {
  'accountSwitch.chip': "新工作階段的 {name} 帳戶：{label}",
  'accountSwitch.tip': "切換新工作階段的 {name} 帳戶",
  'accountSwitch.menu': "新工作階段的 {name} 帳戶",
  'accountSwitch.done': "新的 {name} 工作階段將使用 {label}。執行中的工作階段維持不變。",
  'accountSwitch.failed': "無法變更帳戶：{error}",
  'accountSwitch.manage': "管理帳戶…",
  'accountSwitch.thisSession': "此工作階段使用的帳戶：{label}",
  'accountSwitch.continueOn': "在 {label} 上繼續此工作階段",
  'accountSwitch.continued': "工作階段將在 {label} 上繼續。該帳戶的第一輪會重新讀取整段對話。",
  'accountSwitch.notContinued': "無法繼續工作階段：{error}",
  'accountSwitch.foot': '每個新工作階段都使用勾選的帳戶：你的、你的負責人的，以及它們的執行者和審查者的。執行中的工作階段維持原帳戶。在「設定 > 專案」中該專案的頁面上設定了專屬帳戶的專案會保留該帳戶。',
  'accountSwitch.startsOn': '新的 {name} 工作階段使用',
  'accountSwitch.continueSub': '結束「{session}」，並在此選項卡中以 {label} 開啟同一段對話。它在那裡的第一輪會重新讀取整段對話。',
  'accountSwitch.waitsTurn': '等待這一輪結束。',
  'accountSwitch.nearTitle': '{label} 已用掉本週的 {pct}%',
  'accountSwitch.nearText': '新的 {name} 工作階段仍使用 {label}。',
  'accountSwitch.nextUsed': '{label} 已用掉本週的 {pct}%。',
  'accountSwitch.resets': '{label} 於 {when} 重置。',
  'accountSwitch.startOn': '新工作階段改用 {label}',
  'accountSwitch.continueTab': '以 {label} 繼續「{session}」',
  'accountSwitch.allTitle': '每個 {name} 帳戶都已用掉本週的 {pct}%',
  'accountSwitch.allText': '新工作階段維持使用 {label}（本週 {pct}%）。在有帳戶重置之前不會切換。最早重置：{first}，{when}。',
  'accountSwitch.close': '關閉',
  'accountSwitch.leadsAny': '負責人可使用我的任何帳戶',
  'accountSwitch.clickOnly': '{name} 只在你按下時切換：它的用量數字來自它自己的工作階段。',
  'accountSwitch.notContinuedBack': '工作階段未能繼續：{error}。它已在原本執行的帳戶上重新開啟。',
  'accountSwitch.nearAt': '勾選的帳戶用量達到以下比例時顯示上限卡片',
  'accountSwitch.nearAtOption': '本週的 {pct}%',
  'accountSwitch.leadsAnySub': '預設關閉。團隊負責人可在你的任何帳戶上啟動工作階段並移動自己；每次啟動都會在其聊天室中說明。執行者和審查者維持使用你的帳戶。',
};

export const es = {
  'accountSwitch.chip': "Cuenta de {name} para sesiones nuevas: {label}",
  'accountSwitch.tip': "Cambiar la cuenta de {name} para sesiones nuevas",
  'accountSwitch.menu': "Cuenta de {name} para sesiones nuevas",
  'accountSwitch.done': "Las sesiones nuevas de {name} empiezan con {label}. Las que están en curso conservan la suya.",
  'accountSwitch.failed': "No se cambió la cuenta: {error}",
  'accountSwitch.manage': "Administrar cuentas…",
  'accountSwitch.thisSession': "Esta sesión usa {label}",
  'accountSwitch.continueOn': "Continuar esta sesión con {label}",
  'accountSwitch.continued': "La sesión continúa con {label}. Su primer turno allí vuelve a leer toda la conversación.",
  'accountSwitch.notContinued': "No se continuó la sesión: {error}",
  'accountSwitch.foot': 'Cada sesión nueva empieza con la cuenta marcada: la tuya, la de tus líderes y la de sus trabajadores y revisores. Las sesiones en curso conservan la suya. Un proyecto con su propia cuenta en Ajustes > Proyectos, en la página del proyecto, la conserva.',
  'accountSwitch.startsOn': 'Las sesiones nuevas de {name} empiezan con',
  'accountSwitch.continueSub': 'Termina “{session}” y abre la misma conversación con {label} en esta pestaña. Su primer turno allí vuelve a leer toda la conversación.',
  'accountSwitch.waitsTurn': 'Espera a que termine este turno.',
  'accountSwitch.nearTitle': '{label} ha usado el {pct}% de su semana',
  'accountSwitch.nearText': 'Las sesiones nuevas de {name} siguen empezando con {label}.',
  'accountSwitch.nextUsed': '{label} ha usado el {pct}% de su semana.',
  'accountSwitch.resets': '{label} se reinicia {when}.',
  'accountSwitch.startOn': 'Iniciar sesiones nuevas con {label}',
  'accountSwitch.continueTab': 'Continuar “{session}” con {label}',
  'accountSwitch.allTitle': 'Todas las cuentas de {name} han usado el {pct}% de su semana',
  'accountSwitch.allText': 'Las sesiones nuevas siguen con {label} (semana {pct}%). No cambia nada hasta el reinicio de una cuenta. Primer reinicio: {first}, {when}.',
  'accountSwitch.close': 'Cerrar',
  'accountSwitch.leadsAny': 'Los líderes pueden usar cualquiera de mis cuentas',
  'accountSwitch.clickOnly': '{name} solo cambia cuando haces clic: sus cifras de uso vienen de sus propias sesiones.',
  'accountSwitch.notContinuedBack': 'La sesión no se continuó: {error}. Se volvió a abrir con la cuenta en la que se ejecutaba.',
  'accountSwitch.nearAt': 'Mostrar la tarjeta de límite cuando la cuenta marcada haya usado',
  'accountSwitch.nearAtOption': 'el {pct}% de su semana',
  'accountSwitch.leadsAnySub': 'Desactivado de forma predeterminada. Un líder de equipo puede iniciar sesiones en cualquiera de tus cuentas y cambiarse a sí mismo; cada inicio lo indica en su sala. Los trabajadores y revisores se quedan en las tuyas.',
};

export const fr = {
  'accountSwitch.chip': "Compte {name} pour les nouvelles sessions : {label}",
  'accountSwitch.tip': "Changer le compte {name} des nouvelles sessions",
  'accountSwitch.menu': "Compte {name} pour les nouvelles sessions",
  'accountSwitch.done': 'Les nouvelles sessions {name} démarrent sur {label}. Les sessions en cours gardent le leur.',
  'accountSwitch.failed': "Le compte n’a pas été changé : {error}",
  'accountSwitch.manage': "Gérer les comptes…",
  'accountSwitch.thisSession': "Cette session utilise {label}",
  'accountSwitch.continueOn': 'Continuer cette session sur {label}',
  'accountSwitch.continued': 'La session continue sur {label}. Son premier tour y relit toute la conversation.',
  'accountSwitch.notContinued': "La session n’a pas été continuée : {error}",
  'accountSwitch.foot': 'Chaque nouvelle session démarre sur le compte coché : les vôtres, celles de vos responsables, de leurs exécutants et de leurs relecteurs. Les sessions en cours gardent le leur. Un projet réglé sur son propre compte dans Réglages > Projets, sur la page du projet, le garde.',
  'accountSwitch.startsOn': 'Les nouvelles sessions {name} démarrent sur',
  'accountSwitch.continueSub': 'Termine « {session} » et ouvre la même conversation sur {label} dans cet onglet. Son premier tour y relit toute la conversation.',
  'accountSwitch.waitsTurn': 'Attend la fin de ce tour.',
  'accountSwitch.nearTitle': '{label} a utilisé {pct} % de sa semaine',
  'accountSwitch.nearText': 'Les nouvelles sessions {name} démarrent toujours sur {label}.',
  'accountSwitch.nextUsed': '{label} a utilisé {pct} % de sa semaine.',
  'accountSwitch.resets': '{label} se réinitialise {when}.',
  'accountSwitch.startOn': 'Démarrer les nouvelles sessions sur {label}',
  'accountSwitch.continueTab': 'Continuer « {session} » sur {label}',
  'accountSwitch.allTitle': 'Chaque compte {name} a utilisé {pct} % de sa semaine',
  'accountSwitch.allText': 'Les nouvelles sessions restent sur {label} (semaine {pct} %). Rien ne change avant qu’un compte se réinitialise. Première réinitialisation : {first}, {when}.',
  'accountSwitch.close': 'Fermer',
  'accountSwitch.leadsAny': 'Les responsables peuvent utiliser n’importe lequel de mes comptes',
  'accountSwitch.clickOnly': '{name} ne change que lorsque vous cliquez : ses chiffres d’utilisation viennent de ses propres sessions.',
  'accountSwitch.notContinuedBack': 'La session n’a pas été continuée : {error}. Elle s’est rouverte sur le compte où elle tournait.',
  'accountSwitch.nearAt': 'Afficher la carte de limite quand le compte coché a utilisé',
  'accountSwitch.nearAtOption': '{pct} % de sa semaine',
  'accountSwitch.leadsAnySub': 'Désactivé par défaut. Un responsable d’équipe peut démarrer des sessions sur n’importe lequel de vos comptes et s’y déplacer ; chaque démarrage l’indique dans sa salle. Les exécutants et les relecteurs restent sur les vôtres.',
};

export const pt = {
  'accountSwitch.chip': "Conta do {name} para novas sessões: {label}",
  'accountSwitch.tip': "Trocar a conta do {name} para novas sessões",
  'accountSwitch.menu': "Conta do {name} para novas sessões",
  'accountSwitch.done': "Novas sessões do {name} começam com {label}. As sessões em andamento mantêm a delas.",
  'accountSwitch.failed': "A conta não foi alterada: {error}",
  'accountSwitch.manage': "Gerenciar contas…",
  'accountSwitch.thisSession': "Esta sessão usa {label}",
  'accountSwitch.continueOn': "Continuar esta sessão com {label}",
  'accountSwitch.continued': "A sessão continua com {label}. O primeiro turno lá relê a conversa inteira.",
  'accountSwitch.notContinued': "A sessão não foi continuada: {error}",
  'accountSwitch.foot': 'Toda nova sessão começa na conta marcada: a sua, a dos seus líderes e a dos executores e revisores deles. As sessões em andamento mantêm a delas. Um projeto com conta própria em Configurações > Projetos, na página do projeto, a mantém.',
  'accountSwitch.startsOn': 'Novas sessões do {name} começam em',
  'accountSwitch.continueSub': 'Encerra “{session}” e abre a mesma conversa em {label} nesta aba. O primeiro turno lá relê a conversa inteira.',
  'accountSwitch.waitsTurn': 'Espera este turno terminar.',
  'accountSwitch.nearTitle': '{label} usou {pct}% da semana',
  'accountSwitch.nearText': 'Novas sessões do {name} ainda começam em {label}.',
  'accountSwitch.nextUsed': '{label} usou {pct}% da semana.',
  'accountSwitch.resets': '{label} é redefinida {when}.',
  'accountSwitch.startOn': 'Iniciar novas sessões em {label}',
  'accountSwitch.continueTab': 'Continuar “{session}” em {label}',
  'accountSwitch.allTitle': 'Todas as contas do {name} usaram {pct}% da semana',
  'accountSwitch.allText': 'Novas sessões ficam em {label} (semana {pct}%). Nada é trocado até uma conta ser redefinida. Primeira redefinição: {first}, {when}.',
  'accountSwitch.close': 'Fechar',
  'accountSwitch.leadsAny': 'Líderes podem usar qualquer uma das minhas contas',
  'accountSwitch.clickOnly': 'O {name} só troca quando você clica: os números de uso vêm das próprias sessões dele.',
  'accountSwitch.notContinuedBack': 'A sessão não foi continuada: {error}. Ela reabriu na conta em que estava.',
  'accountSwitch.nearAt': 'Mostrar o cartão de limite quando a conta marcada tiver usado',
  'accountSwitch.nearAtOption': '{pct}% da semana',
  'accountSwitch.leadsAnySub': 'Desligado por padrão. Um líder de equipe pode iniciar sessões em qualquer uma das suas contas e trocar a própria; cada início é avisado na sala dele. Executores e revisores ficam na sua.',
};
