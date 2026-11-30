// Ticket 1123 (first use; owner-approved mockup docs/design/first-use-1123, 2026-11-25): Quick setup's folder and first
// prompt (T1), and the one-field MCP add with its restart line (T10). English only until the release language pass.
declare module '../index' {
  interface AreaKeys {
    'firstUse.quick.body': true;
    'firstUse.folder': true;
    'firstUse.lastUsed': true;
    'firstUse.choose': true;
    'firstUse.prompt': true;
    'firstUse.promptHint': true;
    'firstUse.start': true;
    'firstUse.addOnly': true;
    'firstUse.mcp.paste': true;
    'firstUse.mcp.name': true;
    'firstUse.mcp.hint': true;
    'firstUse.mcp.added': true;
    'firstUse.mcp.restart': true;
    'firstUse.mcp.keeps': true;
    'firstUse.mcp.new': true;
    'firstUse.mcp.agentLine': true;
    'firstUse.mcp.remote': true;
    'firstUse.mcp.envDropped': true;
    'firstUse.mcp.working': true;
    'firstUse.ago.now': true;
    'firstUse.ago.m.one': true;
    'firstUse.ago.m.other': true;
    'firstUse.ago.h.one': true;
    'firstUse.ago.h.other': true;
    'firstUse.ago.d.one': true;
    'firstUse.ago.d.other': true;
    'firstUse.rowPlus': true;
    'firstUse.cmd.worktreeAgent': true;
    'firstUse.why.noRepo': true;
  }
}

export const en = {
  'firstUse.quick.body': 'Pick a folder and tell {name} what to do. The recommended settings below apply when you start.',
  'firstUse.folder': 'Folder',
  'firstUse.lastUsed': 'last used with {agent}, {when}',
  'firstUse.choose': 'Choose folder…',
  'firstUse.prompt': 'First prompt',
  'firstUse.promptHint': 'What should {name} do?',
  'firstUse.start': 'Start {name}',
  'firstUse.addOnly': 'Add a project without starting',
  'firstUse.mcp.paste': 'Paste a command',
  'firstUse.mcp.name': 'Name',
  'firstUse.mcp.hint': 'Taken from the command; Enter adds. A pasted "claude mcp add NAME -- …" line works too.',
  'firstUse.mcp.added': 'Added {name}. Sessions started from now on get it.',
  'firstUse.mcp.restart': 'Restart {name} with it',
  'firstUse.mcp.keeps': 'Keeps the conversation',
  'firstUse.mcp.new': 'New session',
  'firstUse.mcp.agentLine': 'This line runs claude or codex itself. Paste a "claude mcp add NAME -- COMMAND" line or the server\'s own command.',
  'firstUse.mcp.remote': 'Only local servers that run a command can be added here; this line adds a remote (http or sse) server.',
  'firstUse.mcp.envDropped': 'Not added: the values of {names}. Servers added here get no environment values.',
  'firstUse.mcp.working': '{name} is busy (working or waiting for you). Restart once it is idle.',
  'firstUse.ago.now': 'just now',
  'firstUse.ago.m.one': '1 minute ago',
  'firstUse.ago.m.other': '{n} minutes ago',
  'firstUse.ago.h.one': '1 hour ago',
  'firstUse.ago.h.other': '{n} hours ago',
  'firstUse.ago.d.one': '1 day ago',
  'firstUse.ago.d.other': '{n} days ago',
  // Ticket 1130 (B-L1): the project row's "+" (C1) and the one-chord worktree agent (C2).
  'firstUse.rowPlus': 'New {agent} session in {name}',
  'firstUse.cmd.worktreeAgent': 'New agent in a new worktree',
  'firstUse.why.noRepo': 'No worktree here: this folder is not a Git repository, or it is on another machine',
};

export const ko = {
  'firstUse.quick.body': '폴더를 고르고 {name}에게 할 일을 적으세요. 시작할 때 아래 추천 설정이 적용됩니다.',
  'firstUse.folder': '폴더',
  'firstUse.lastUsed': '마지막 사용: {agent}, {when}',
  'firstUse.choose': '폴더 선택…',
  'firstUse.prompt': '첫 프롬프트',
  'firstUse.promptHint': '{name}에게 무엇을 맡길까요?',
  'firstUse.start': '{name} 시작',
  'firstUse.addOnly': '시작하지 않고 프로젝트 추가',
  'firstUse.mcp.paste': '명령 붙여 넣기',
  'firstUse.mcp.name': '이름',
  'firstUse.mcp.hint': '명령에서 가져옵니다. Enter를 누르면 추가합니다. 붙여 넣은 "claude mcp add NAME -- …" 줄도 됩니다.',
  'firstUse.mcp.added': '{name}을(를) 추가했습니다. 이제부터 시작하는 세션이 받습니다.',
  'firstUse.mcp.restart': '이 서버를 넣고 {name} 다시 시작',
  'firstUse.mcp.keeps': '대화 유지',
  'firstUse.mcp.new': '새 세션',
  'firstUse.mcp.agentLine': '이 줄은 claude나 codex 자체를 실행합니다. "claude mcp add NAME -- COMMAND" 줄이나 서버 자체 명령을 붙여 넣으세요.',
  'firstUse.mcp.remote': '여기서는 명령을 실행하는 로컬 서버만 추가할 수 있습니다. 이 줄은 원격(http 또는 sse) 서버를 추가합니다.',
  'firstUse.mcp.envDropped': '추가하지 않음: {names}의 값. 여기서 추가한 서버는 환경 값을 받지 않습니다.',
  'firstUse.mcp.working': '{name}이(가) 바쁩니다(작업 중이거나 내 답 대기). 쉬고 있을 때 다시 시작하세요.',
  'firstUse.ago.now': '방금',
  'firstUse.ago.m.one': '1분 전',
  'firstUse.ago.m.other': '{n}분 전',
  'firstUse.ago.h.one': '1시간 전',
  'firstUse.ago.h.other': '{n}시간 전',
  'firstUse.ago.d.one': '1일 전',
  'firstUse.ago.d.other': '{n}일 전',
  'firstUse.rowPlus': '{name}에 새 {agent} 세션',
  'firstUse.cmd.worktreeAgent': '새 워크트리에 새 에이전트',
  'firstUse.why.noRepo': '여기엔 워크트리가 없습니다: 이 폴더는 Git 저장소가 아니거나 다른 머신에 있습니다',
};

export const ja = {
  'firstUse.quick.body': 'フォルダーを選んで、{name} に何をするか伝えてください。開始時に下のおすすめ設定が適用されます。',
  'firstUse.folder': 'フォルダー',
  'firstUse.lastUsed': '最後に {agent} で使用、{when}',
  'firstUse.choose': 'フォルダーを選択…',
  'firstUse.prompt': '最初のプロンプト',
  'firstUse.promptHint': '{name} に何をしてもらいますか？',
  'firstUse.start': '{name} を開始',
  'firstUse.addOnly': '開始せずにプロジェクトを追加',
  'firstUse.mcp.paste': 'コマンドを貼り付け',
  'firstUse.mcp.name': '名前',
  'firstUse.mcp.hint': 'コマンドから取得されます。Enter で追加。「claude mcp add NAME -- …」の行を貼り付けても使えます。',
  'firstUse.mcp.added': '{name} を追加しました。今後開始するセッションで使えます。',
  'firstUse.mcp.restart': '{name} を再起動して適用',
  'firstUse.mcp.keeps': '会話は保持されます',
  'firstUse.mcp.new': '新規セッション',
  'firstUse.mcp.agentLine': 'この行は claude または codex 自体を実行します。「claude mcp add NAME -- COMMAND」の行か、サーバー自身のコマンドを貼り付けてください。',
  'firstUse.mcp.remote': 'ここで追加できるのはコマンドを実行するローカルサーバーだけです。この行はリモート（http または sse）サーバーを追加します。',
  'firstUse.mcp.envDropped': '追加されませんでした：{names} の値。ここで追加したサーバーには環境変数の値が渡されません。',
  'firstUse.mcp.working': '{name} は処理中です（作業中またはあなたの対応待ち）。アイドルになってから再起動してください。',
  'firstUse.ago.now': 'たった今',
  'firstUse.ago.m.one': '1 分前',
  'firstUse.ago.m.other': '{n} 分前',
  'firstUse.ago.h.one': '1 時間前',
  'firstUse.ago.h.other': '{n} 時間前',
  'firstUse.ago.d.one': '1 日前',
  'firstUse.ago.d.other': '{n} 日前',
  'firstUse.rowPlus': '{name} で新しい {agent} セッション',
  'firstUse.cmd.worktreeAgent': '新しいワークツリーで新しいエージェント',
  'firstUse.why.noRepo': 'ここにはワークツリーがありません：このフォルダーは Git リポジトリではないか、別のマシンにあります',
};

export const zhHans = {
  'firstUse.quick.body': '选择一个文件夹，告诉 {name} 要做什么。下方的推荐设置会在你开始时应用。',
  'firstUse.folder': '文件夹',
  'firstUse.lastUsed': '上次与 {agent} 一起使用，{when}',
  'firstUse.choose': '选择文件夹…',
  'firstUse.prompt': '第一个提示',
  'firstUse.promptHint': '{name} 应该做什么？',
  'firstUse.start': '启动 {name}',
  'firstUse.addOnly': '仅添加项目，不启动',
  'firstUse.mcp.paste': '粘贴命令',
  'firstUse.mcp.name': '名称',
  'firstUse.mcp.hint': '取自命令；按 Enter 添加。也可以粘贴“claude mcp add NAME -- …”这样的行。',
  'firstUse.mcp.added': '已添加 {name}。从现在起启动的会话会获得它。',
  'firstUse.mcp.restart': '重启 {name} 以加载它',
  'firstUse.mcp.keeps': '保留对话',
  'firstUse.mcp.new': '新建会话',
  'firstUse.mcp.agentLine': '这一行会运行 claude 或 codex 本身。请粘贴“claude mcp add NAME -- COMMAND”行或服务器自己的命令。',
  'firstUse.mcp.remote': '这里只能添加运行命令的本地服务器；这一行添加的是远程服务器（http 或 sse）。',
  'firstUse.mcp.envDropped': '未添加 {names} 的值。在这里添加的服务器不会获得环境变量值。',
  'firstUse.mcp.working': '{name} 正忙（工作中或在等你）。空闲后再重启。',
  'firstUse.ago.now': '刚刚',
  'firstUse.ago.m.one': '1 分钟前',
  'firstUse.ago.m.other': '{n} 分钟前',
  'firstUse.ago.h.one': '1 小时前',
  'firstUse.ago.h.other': '{n} 小时前',
  'firstUse.ago.d.one': '1 天前',
  'firstUse.ago.d.other': '{n} 天前',
  'firstUse.rowPlus': '在 {name} 中新建 {agent} 会话',
  'firstUse.cmd.worktreeAgent': '在新工作树中新建代理',
  'firstUse.why.noRepo': '这里没有工作树：此文件夹不是 Git 仓库，或位于另一台机器上',
};

export const zhHant = {
  'firstUse.quick.body': '選擇資料夾並告訴 {name} 要做什麼。開始時會套用下方的建議設定。',
  'firstUse.folder': '資料夾',
  'firstUse.lastUsed': '上次與 {agent} 一起使用，{when}',
  'firstUse.choose': '選擇資料夾…',
  'firstUse.prompt': '第一個提示詞',
  'firstUse.promptHint': '{name} 要做什麼？',
  'firstUse.start': '啟動 {name}',
  'firstUse.addOnly': '新增專案但不啟動',
  'firstUse.mcp.paste': '貼上指令',
  'firstUse.mcp.name': '名稱',
  'firstUse.mcp.hint': '取自指令；按 Enter 新增。貼上「claude mcp add NAME -- …」這樣的行也可以。',
  'firstUse.mcp.added': '已新增 {name}。從現在起啟動的工作階段會取得它。',
  'firstUse.mcp.restart': '重新啟動 {name} 以載入它',
  'firstUse.mcp.keeps': '保留對話',
  'firstUse.mcp.new': '新增工作階段',
  'firstUse.mcp.agentLine': '這一行會執行 claude 或 codex 本身。請貼上「claude mcp add NAME -- COMMAND」這樣的行，或伺服器本身的指令。',
  'firstUse.mcp.remote': '這裡只能新增執行指令的本機伺服器；這一行新增的是遠端（http 或 sse）伺服器。',
  'firstUse.mcp.envDropped': '未新增：{names} 的值。在這裡新增的伺服器不會取得環境變數值。',
  'firstUse.mcp.working': '{name} 正忙（進行中或等你處理）。請等它閒置後再重新啟動。',
  'firstUse.ago.now': '剛剛',
  'firstUse.ago.m.one': '1 分鐘前',
  'firstUse.ago.m.other': '{n} 分鐘前',
  'firstUse.ago.h.one': '1 小時前',
  'firstUse.ago.h.other': '{n} 小時前',
  'firstUse.ago.d.one': '1 天前',
  'firstUse.ago.d.other': '{n} 天前',
  'firstUse.rowPlus': '在 {name} 中新增 {agent} 工作階段',
  'firstUse.cmd.worktreeAgent': '在新工作樹中新增代理',
  'firstUse.why.noRepo': '這裡沒有工作樹：此資料夾不是 Git 儲存庫，或位於另一台機器上',
};

export const es = {
  'firstUse.quick.body': 'Elige una carpeta y dile a {name} qué hacer. Los ajustes recomendados de abajo se aplican al empezar.',
  'firstUse.folder': 'Carpeta',
  'firstUse.lastUsed': 'usada por última vez con {agent}, {when}',
  'firstUse.choose': 'Elegir carpeta…',
  'firstUse.prompt': 'Primer mensaje',
  'firstUse.promptHint': '¿Qué debe hacer {name}?',
  'firstUse.start': 'Iniciar {name}',
  'firstUse.addOnly': 'Añadir un proyecto sin iniciar',
  'firstUse.mcp.paste': 'Pegar un comando',
  'firstUse.mcp.name': 'Nombre',
  'firstUse.mcp.hint': 'Se toma del comando; Enter lo añade. También funciona una línea pegada “claude mcp add NAME -- …”.',
  'firstUse.mcp.added': 'Se añadió {name}. Las sesiones iniciadas a partir de ahora lo reciben.',
  'firstUse.mcp.restart': 'Reiniciar {name} con él',
  'firstUse.mcp.keeps': 'Conserva la conversación',
  'firstUse.mcp.new': 'Nueva sesión',
  'firstUse.mcp.agentLine': 'Esta línea ejecuta claude o codex directamente. Pega una línea “claude mcp add NAME -- COMMAND” o el comando propio del servidor.',
  'firstUse.mcp.remote': 'Aquí solo se pueden añadir servidores locales que ejecutan un comando; esta línea añade un servidor remoto (http o sse).',
  'firstUse.mcp.envDropped': 'No se añadieron: los valores de {names}. Los servidores añadidos aquí no reciben valores de entorno.',
  'firstUse.mcp.working': '{name} está ocupada (trabajando o esperándote). Reiníciala cuando esté inactiva.',
  'firstUse.ago.now': 'ahora mismo',
  'firstUse.ago.m.one': 'hace 1 minuto',
  'firstUse.ago.m.other': 'hace {n} minutos',
  'firstUse.ago.h.one': 'hace 1 hora',
  'firstUse.ago.h.other': 'hace {n} horas',
  'firstUse.ago.d.one': 'hace 1 día',
  'firstUse.ago.d.other': 'hace {n} días',
  'firstUse.rowPlus': 'Nueva sesión de {agent} en {name}',
  'firstUse.cmd.worktreeAgent': 'Nuevo agente en un árbol de trabajo nuevo',
  'firstUse.why.noRepo': 'Aquí no hay árbol de trabajo: esta carpeta no es un repositorio Git o está en otra máquina',
};

export const fr = {
  'firstUse.quick.body': 'Choisissez un dossier et dites à {name} quoi faire. Les réglages recommandés ci-dessous s’appliquent au démarrage.',
  'firstUse.folder': 'Dossier',
  'firstUse.lastUsed': 'utilisé en dernier avec {agent}, {when}',
  'firstUse.choose': 'Choisir un dossier…',
  'firstUse.prompt': 'Premier message',
  'firstUse.promptHint': 'Que doit faire {name} ?',
  'firstUse.start': 'Démarrer {name}',
  'firstUse.addOnly': 'Ajouter un projet sans démarrer',
  'firstUse.mcp.paste': 'Coller une commande',
  'firstUse.mcp.name': 'Nom',
  'firstUse.mcp.hint': 'Tiré de la commande ; Entrée ajoute. Une ligne « claude mcp add NAME -- … » collée fonctionne aussi.',
  'firstUse.mcp.added': '{name} ajouté. Les sessions démarrées à partir de maintenant le reçoivent.',
  'firstUse.mcp.restart': 'Redémarrer {name} avec ce serveur',
  'firstUse.mcp.keeps': 'Garde la conversation',
  'firstUse.mcp.new': 'Nouvelle session',
  'firstUse.mcp.agentLine': 'Cette ligne lance claude ou codex lui-même. Collez une ligne « claude mcp add NAME -- COMMAND » ou la commande propre au serveur.',
  'firstUse.mcp.remote': 'Seuls les serveurs locaux qui lancent une commande peuvent être ajoutés ici ; cette ligne ajoute un serveur distant (http ou sse).',
  'firstUse.mcp.envDropped': 'Non ajoutées : les valeurs de {names}. Les serveurs ajoutés ici ne reçoivent aucune valeur d’environnement.',
  'firstUse.mcp.working': '{name} est occupé (au travail ou en attente de votre réponse). Redémarrez-le une fois inactif.',
  'firstUse.ago.now': 'à l’instant',
  'firstUse.ago.m.one': 'il y a 1 minute',
  'firstUse.ago.m.other': 'il y a {n} minutes',
  'firstUse.ago.h.one': 'il y a 1 heure',
  'firstUse.ago.h.other': 'il y a {n} heures',
  'firstUse.ago.d.one': 'il y a 1 jour',
  'firstUse.ago.d.other': 'il y a {n} jours',
  'firstUse.rowPlus': 'Nouvelle session {agent} dans {name}',
  'firstUse.cmd.worktreeAgent': 'Nouvel agent dans un nouvel arbre de travail',
  'firstUse.why.noRepo': 'Pas d’arbre de travail ici : ce dossier n’est pas un dépôt Git, ou il est sur une autre machine',
};

export const pt = {
  'firstUse.quick.body': 'Escolha uma pasta e diga ao {name} o que fazer. As configurações recomendadas abaixo valem quando você iniciar.',
  'firstUse.folder': 'Pasta',
  'firstUse.lastUsed': 'usada por último com {agent}, {when}',
  'firstUse.choose': 'Escolher pasta…',
  'firstUse.prompt': 'Primeiro prompt',
  'firstUse.promptHint': 'O que o {name} deve fazer?',
  'firstUse.start': 'Iniciar {name}',
  'firstUse.addOnly': 'Adicionar um projeto sem iniciar',
  'firstUse.mcp.paste': 'Colar um comando',
  'firstUse.mcp.name': 'Nome',
  'firstUse.mcp.hint': 'Tirado do comando; Enter adiciona. Uma linha colada “claude mcp add NAME -- …” também funciona.',
  'firstUse.mcp.added': '{name} adicionado. As sessões iniciadas a partir de agora o recebem.',
  'firstUse.mcp.restart': 'Reiniciar {name} com ele',
  'firstUse.mcp.keeps': 'Mantém a conversa',
  'firstUse.mcp.new': 'Nova sessão',
  'firstUse.mcp.agentLine': 'Esta linha executa o próprio claude ou codex. Cole uma linha “claude mcp add NAME -- COMMAND” ou o comando do próprio servidor.',
  'firstUse.mcp.remote': 'Só servidores locais que executam um comando podem ser adicionados aqui; esta linha adiciona um servidor remoto (http ou sse).',
  'firstUse.mcp.envDropped': 'Não adicionados: os valores de {names}. Servidores adicionados aqui não recebem valores de ambiente.',
  'firstUse.mcp.working': '{name} está ocupado (trabalhando ou esperando por você). Reinicie quando estiver inativo.',
  'firstUse.ago.now': 'agora mesmo',
  'firstUse.ago.m.one': 'há 1 minuto',
  'firstUse.ago.m.other': 'há {n} minutos',
  'firstUse.ago.h.one': 'há 1 hora',
  'firstUse.ago.h.other': 'há {n} horas',
  'firstUse.ago.d.one': 'há 1 dia',
  'firstUse.ago.d.other': 'há {n} dias',
  'firstUse.rowPlus': 'Nova sessão do {agent} em {name}',
  'firstUse.cmd.worktreeAgent': 'Novo agente em uma nova árvore de trabalho',
  'firstUse.why.noRepo': 'Sem árvore de trabalho aqui: esta pasta não é um repositório Git ou está em outra máquina',
};
