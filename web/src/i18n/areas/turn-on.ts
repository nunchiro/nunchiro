// The question before a hook, a skill or an agent plugin is turned on (features/TurnOnSheet.tsx).
declare module '../index' {
  interface AreaKeys {
    'turnOn.ask.hook': true;
    'turnOn.ask.skill': true;
    'turnOn.ask.plugin': true;
    'turnOn.runs.one': true;
    'turnOn.runs.other': true;
    'turnOn.all.one': true;
    'turnOn.all.other': true;
    'turnOn.missing.one': true;
    'turnOn.missing.other': true;
    'turnOn.cut.one': true;
    'turnOn.cut.other': true;
    'turnOn.kind.one': true;
    'turnOn.kind.other': true;
    'turnOn.read': true;
    'turnOn.when.SessionStart': true;
    'turnOn.when.UserPromptSubmit': true;
    'turnOn.when.PreToolUse': true;
    'turnOn.when.PostToolUse': true;
    'turnOn.when.PermissionRequest': true;
    'turnOn.when.Notification': true;
    'turnOn.when.Stop': true;
    'turnOn.when.SubagentStart': true;
    'turnOn.when.SubagentStop': true;
    'turnOn.when.PreCompact': true;
    'turnOn.when.PostCompact': true;
  }
}

export const en = {
  'turnOn.ask.hook': 'Turn on the hook “{name}”?',
  'turnOn.ask.skill': 'Turn on the skill “{name}”?',
  'turnOn.ask.plugin': 'Turn on the agent plugin “{name}”?',
  'turnOn.runs.one': 'It runs {n} hook command by itself, in every new session.',
  'turnOn.runs.other': 'It runs {n} hook commands by itself, in every new session.',
  'turnOn.all.one': 'Its one command is shown. To see what a script does, open it with Edit.',
  'turnOn.all.other': 'All {n} commands are shown. To see what a script does, open it with Edit.',
  'turnOn.missing.one': '{n} of {total} commands is not shown.',
  'turnOn.missing.other': '{n} of {total} commands are not shown.',
  'turnOn.cut.one': '{n} command is cut at 300 characters.',
  'turnOn.cut.other': '{n} commands are cut at 300 characters.',
  'turnOn.kind.one': '{n} hook of another kind is not shown.',
  'turnOn.kind.other': '{n} hooks of another kind are not shown.',
  'turnOn.read': 'Read all of them with Edit before you turn it on.',
  'turnOn.when.SessionStart': 'When a session starts or resumes',
  'turnOn.when.UserPromptSubmit': 'When you send a prompt',
  'turnOn.when.PreToolUse': 'Before the agent uses a tool',
  'turnOn.when.PostToolUse': 'After a tool finishes',
  'turnOn.when.PermissionRequest': 'When the agent asks for a permission',
  'turnOn.when.Notification': 'When the agent sends a notice',
  'turnOn.when.Stop': 'When the agent finishes its turn',
  'turnOn.when.SubagentStart': 'When a subagent starts',
  'turnOn.when.SubagentStop': 'When a subagent finishes',
  'turnOn.when.PreCompact': 'Before the conversation is compacted',
  'turnOn.when.PostCompact': 'After the conversation is compacted',
};

export const ko = {
  'turnOn.ask.hook': '“{name}” 훅을 켜시겠습니까?',
  'turnOn.ask.skill': '“{name}” 스킬을 켜시겠습니까?',
  'turnOn.ask.plugin': '“{name}” 에이전트 플러그인을 켜시겠습니까?',
  'turnOn.runs.one': '모든 새 세션에서 훅 명령 {n}개를 자동으로 실행합니다.',
  'turnOn.runs.other': '모든 새 세션에서 훅 명령 {n}개를 자동으로 실행합니다.',
  'turnOn.all.one': '명령 1개가 표시되어 있습니다. 스크립트가 하는 일을 보려면 편집으로 여세요.',
  'turnOn.all.other': '명령 {n}개가 모두 표시되어 있습니다. 스크립트가 하는 일을 보려면 편집으로 여세요.',
  'turnOn.missing.one': '명령 {total}개 중 {n}개가 표시되지 않았습니다.',
  'turnOn.missing.other': '명령 {total}개 중 {n}개가 표시되지 않았습니다.',
  'turnOn.cut.one': '명령 {n}개가 300자에서 잘렸습니다.',
  'turnOn.cut.other': '명령 {n}개가 300자에서 잘렸습니다.',
  'turnOn.kind.one': '다른 종류의 훅 {n}개가 표시되지 않았습니다.',
  'turnOn.kind.other': '다른 종류의 훅 {n}개가 표시되지 않았습니다.',
  'turnOn.read': '켜기 전에 편집으로 모두 읽으세요.',
  'turnOn.when.SessionStart': '세션이 시작되거나 이어질 때',
  'turnOn.when.UserPromptSubmit': '프롬프트를 보낼 때',
  'turnOn.when.PreToolUse': '에이전트가 도구를 쓰기 직전',
  'turnOn.when.PostToolUse': '도구가 끝난 뒤',
  'turnOn.when.PermissionRequest': '에이전트가 권한을 요청할 때',
  'turnOn.when.Notification': '에이전트가 알림을 보낼 때',
  'turnOn.when.Stop': '에이전트가 턴을 마칠 때',
  'turnOn.when.SubagentStart': '하위 에이전트가 시작될 때',
  'turnOn.when.SubagentStop': '하위 에이전트가 끝날 때',
  'turnOn.when.PreCompact': '대화가 압축되기 직전',
  'turnOn.when.PostCompact': '대화가 압축된 뒤',
};

export const ja = {
  'turnOn.ask.hook': 'フック「{name}」をオンにしますか？',
  'turnOn.ask.skill': 'スキル「{name}」をオンにしますか？',
  'turnOn.ask.plugin': 'エージェントプラグイン「{name}」をオンにしますか？',
  'turnOn.runs.one': '新しいセッションごとに、フックのコマンド {n} 件を自動で実行します。',
  'turnOn.runs.other': '新しいセッションごとに、フックのコマンド {n} 件を自動で実行します。',
  'turnOn.all.one': 'コマンド 1 件を表示しています。スクリプトの内容を見るには「編集」で開いてください。',
  'turnOn.all.other': 'コマンド {n} 件をすべて表示しています。スクリプトの内容を見るには「編集」で開いてください。',
  'turnOn.missing.one': '{total} 件のコマンドのうち {n} 件は表示されていません。',
  'turnOn.missing.other': '{total} 件のコマンドのうち {n} 件は表示されていません。',
  'turnOn.cut.one': 'コマンド {n} 件が 300 文字で切り詰められています。',
  'turnOn.cut.other': 'コマンド {n} 件が 300 文字で切り詰められています。',
  'turnOn.kind.one': 'ほかの種類のフック {n} 件は表示されていません。',
  'turnOn.kind.other': 'ほかの種類のフック {n} 件は表示されていません。',
  'turnOn.read': 'オンにする前に「編集」ですべて読んでください。',
  'turnOn.when.SessionStart': 'セッションの開始時または再開時',
  'turnOn.when.UserPromptSubmit': 'プロンプトを送信したとき',
  'turnOn.when.PreToolUse': 'エージェントがツールを使う前',
  'turnOn.when.PostToolUse': 'ツールの終了後',
  'turnOn.when.PermissionRequest': 'エージェントが権限を求めたとき',
  'turnOn.when.Notification': 'エージェントが通知を送ったとき',
  'turnOn.when.Stop': 'エージェントがターンを終えたとき',
  'turnOn.when.SubagentStart': 'サブエージェントの開始時',
  'turnOn.when.SubagentStop': 'サブエージェントの終了時',
  'turnOn.when.PreCompact': '会話が圧縮される前',
  'turnOn.when.PostCompact': '会話が圧縮された後',
};

export const zhHans = {
  'turnOn.ask.hook': '要开启钩子“{name}”吗？',
  'turnOn.ask.skill': '要开启技能“{name}”吗？',
  'turnOn.ask.plugin': '要开启代理插件“{name}”吗？',
  'turnOn.runs.one': '它会在每个新会话中自动运行 {n} 条钩子命令。',
  'turnOn.runs.other': '它会在每个新会话中自动运行 {n} 条钩子命令。',
  'turnOn.all.one': '已显示它的 1 条命令。要查看脚本的内容，请用“编辑”打开。',
  'turnOn.all.other': '已显示全部 {n} 条命令。要查看脚本的内容，请用“编辑”打开。',
  'turnOn.missing.one': '{total} 条命令中有 {n} 条未显示。',
  'turnOn.missing.other': '{total} 条命令中有 {n} 条未显示。',
  'turnOn.cut.one': '{n} 条命令在 300 个字符处被截断。',
  'turnOn.cut.other': '{n} 条命令在 300 个字符处被截断。',
  'turnOn.kind.one': '{n} 个其他类型的钩子未显示。',
  'turnOn.kind.other': '{n} 个其他类型的钩子未显示。',
  'turnOn.read': '开启前请用“编辑”全部阅读。',
  'turnOn.when.SessionStart': '会话启动或恢复时',
  'turnOn.when.UserPromptSubmit': '你发送提示词时',
  'turnOn.when.PreToolUse': '代理使用工具之前',
  'turnOn.when.PostToolUse': '工具完成之后',
  'turnOn.when.PermissionRequest': '代理请求权限时',
  'turnOn.when.Notification': '代理发出通知时',
  'turnOn.when.Stop': '代理结束本轮时',
  'turnOn.when.SubagentStart': '子代理启动时',
  'turnOn.when.SubagentStop': '子代理结束时',
  'turnOn.when.PreCompact': '对话压缩之前',
  'turnOn.when.PostCompact': '对话压缩之后',
};

export const zhHant = {
  'turnOn.ask.hook': '要開啟掛鉤「{name}」嗎？',
  'turnOn.ask.skill': '要開啟技能「{name}」嗎？',
  'turnOn.ask.plugin': '要開啟代理外掛「{name}」嗎？',
  'turnOn.runs.one': '它會在每個新工作階段中自動執行 {n} 個掛鉤指令。',
  'turnOn.runs.other': '它會在每個新工作階段中自動執行 {n} 個掛鉤指令。',
  'turnOn.all.one': '已顯示它的 1 個指令。要查看指令碼的內容，請用「編輯」開啟。',
  'turnOn.all.other': '已顯示全部 {n} 個指令。要查看指令碼的內容，請用「編輯」開啟。',
  'turnOn.missing.one': '{total} 個指令中有 {n} 個未顯示。',
  'turnOn.missing.other': '{total} 個指令中有 {n} 個未顯示。',
  'turnOn.cut.one': '{n} 個指令在 300 個字元處被截斷。',
  'turnOn.cut.other': '{n} 個指令在 300 個字元處被截斷。',
  'turnOn.kind.one': '{n} 個其他種類的掛鉤未顯示。',
  'turnOn.kind.other': '{n} 個其他種類的掛鉤未顯示。',
  'turnOn.read': '開啟前請用「編輯」全部閱讀。',
  'turnOn.when.SessionStart': '工作階段啟動或繼續時',
  'turnOn.when.UserPromptSubmit': '你送出提示詞時',
  'turnOn.when.PreToolUse': '代理使用工具之前',
  'turnOn.when.PostToolUse': '工具完成之後',
  'turnOn.when.PermissionRequest': '代理要求權限時',
  'turnOn.when.Notification': '代理發出通知時',
  'turnOn.when.Stop': '代理結束本輪時',
  'turnOn.when.SubagentStart': '子代理啟動時',
  'turnOn.when.SubagentStop': '子代理結束時',
  'turnOn.when.PreCompact': '對話壓縮之前',
  'turnOn.when.PostCompact': '對話壓縮之後',
};

export const es = {
  'turnOn.ask.hook': '¿Activar el hook “{name}”?',
  'turnOn.ask.skill': '¿Activar la skill “{name}”?',
  'turnOn.ask.plugin': '¿Activar el plugin de agente “{name}”?',
  'turnOn.runs.one': 'Ejecuta {n} comando de hook por sí solo, en cada sesión nueva.',
  'turnOn.runs.other': 'Ejecuta {n} comandos de hooks por sí solo, en cada sesión nueva.',
  'turnOn.all.one': 'Se muestra su único comando. Para ver qué hace un script, ábrelo con Editar.',
  'turnOn.all.other': 'Se muestran los {n} comandos. Para ver qué hace un script, ábrelo con Editar.',
  'turnOn.missing.one': '{n} de {total} comandos no se muestra.',
  'turnOn.missing.other': '{n} de {total} comandos no se muestran.',
  'turnOn.cut.one': '{n} comando está cortado a 300 caracteres.',
  'turnOn.cut.other': '{n} comandos están cortados a 300 caracteres.',
  'turnOn.kind.one': '{n} hook de otro tipo no se muestra.',
  'turnOn.kind.other': '{n} hooks de otro tipo no se muestran.',
  'turnOn.read': 'Léelos todos con Editar antes de activarlo.',
  'turnOn.when.SessionStart': 'Cuando una sesión empieza o se reanuda',
  'turnOn.when.UserPromptSubmit': 'Cuando envías un mensaje',
  'turnOn.when.PreToolUse': 'Antes de que el agente use una herramienta',
  'turnOn.when.PostToolUse': 'Después de que una herramienta termina',
  'turnOn.when.PermissionRequest': 'Cuando el agente pide un permiso',
  'turnOn.when.Notification': 'Cuando el agente envía un aviso',
  'turnOn.when.Stop': 'Cuando el agente termina su turno',
  'turnOn.when.SubagentStart': 'Cuando un subagente empieza',
  'turnOn.when.SubagentStop': 'Cuando un subagente termina',
  'turnOn.when.PreCompact': 'Antes de que se compacte la conversación',
  'turnOn.when.PostCompact': 'Después de que se compacta la conversación',
};

export const fr = {
  'turnOn.ask.hook': 'Activer le hook « {name} » ?',
  'turnOn.ask.skill': 'Activer le skill « {name} » ?',
  'turnOn.ask.plugin': 'Activer le plugin d’agent « {name} » ?',
  'turnOn.runs.one': 'Il exécute {n} commande de hook de lui-même, dans chaque nouvelle session.',
  'turnOn.runs.other': 'Il exécute {n} commandes de hooks de lui-même, dans chaque nouvelle session.',
  'turnOn.all.one': 'Son unique commande est affichée. Pour voir ce que fait un script, ouvrez-le avec Modifier.',
  'turnOn.all.other': 'Les {n} commandes sont toutes affichées. Pour voir ce que fait un script, ouvrez-le avec Modifier.',
  'turnOn.missing.one': '{n} commande sur {total} n’est pas affichée.',
  'turnOn.missing.other': '{n} commandes sur {total} ne sont pas affichées.',
  'turnOn.cut.one': '{n} commande est coupée à 300 caractères.',
  'turnOn.cut.other': '{n} commandes sont coupées à 300 caractères.',
  'turnOn.kind.one': '{n} hook d’un autre type n’est pas affiché.',
  'turnOn.kind.other': '{n} hooks d’un autre type ne sont pas affichés.',
  'turnOn.read': 'Lisez-les tous avec Modifier avant de l’activer.',
  'turnOn.when.SessionStart': 'Quand une session démarre ou reprend',
  'turnOn.when.UserPromptSubmit': 'Quand vous envoyez un message',
  'turnOn.when.PreToolUse': 'Avant que l’agent utilise un outil',
  'turnOn.when.PostToolUse': 'Après la fin d’un outil',
  'turnOn.when.PermissionRequest': 'Quand l’agent demande une autorisation',
  'turnOn.when.Notification': 'Quand l’agent envoie une notification',
  'turnOn.when.Stop': 'Quand l’agent termine son tour',
  'turnOn.when.SubagentStart': 'Quand un sous-agent démarre',
  'turnOn.when.SubagentStop': 'Quand un sous-agent se termine',
  'turnOn.when.PreCompact': 'Avant que la conversation soit compactée',
  'turnOn.when.PostCompact': 'Après le compactage de la conversation',
};

export const pt = {
  'turnOn.ask.hook': 'Ativar o hook “{name}”?',
  'turnOn.ask.skill': 'Ativar a skill “{name}”?',
  'turnOn.ask.plugin': 'Ativar o plugin de agente “{name}”?',
  'turnOn.runs.one': 'Ele executa {n} comando de hook por conta própria, em toda nova sessão.',
  'turnOn.runs.other': 'Ele executa {n} comandos de hooks por conta própria, em toda nova sessão.',
  'turnOn.all.one': 'O único comando dele está à mostra. Para ver o que um script faz, abra-o com Editar.',
  'turnOn.all.other': 'Todos os {n} comandos estão à mostra. Para ver o que um script faz, abra-o com Editar.',
  'turnOn.missing.one': '{n} de {total} comandos não é mostrado.',
  'turnOn.missing.other': '{n} de {total} comandos não são mostrados.',
  'turnOn.cut.one': '{n} comando está cortado em 300 caracteres.',
  'turnOn.cut.other': '{n} comandos estão cortados em 300 caracteres.',
  'turnOn.kind.one': '{n} hook de outro tipo não é mostrado.',
  'turnOn.kind.other': '{n} hooks de outro tipo não são mostrados.',
  'turnOn.read': 'Leia todos com Editar antes de ativá-lo.',
  'turnOn.when.SessionStart': 'Quando uma sessão começa ou é retomada',
  'turnOn.when.UserPromptSubmit': 'Quando você envia um prompt',
  'turnOn.when.PreToolUse': 'Antes de o agente usar uma ferramenta',
  'turnOn.when.PostToolUse': 'Depois que uma ferramenta termina',
  'turnOn.when.PermissionRequest': 'Quando o agente pede uma permissão',
  'turnOn.when.Notification': 'Quando o agente envia um aviso',
  'turnOn.when.Stop': 'Quando o agente termina o turno',
  'turnOn.when.SubagentStart': 'Quando um subagente começa',
  'turnOn.when.SubagentStop': 'Quando um subagente termina',
  'turnOn.when.PreCompact': 'Antes de a conversa ser compactada',
  'turnOn.when.PostCompact': 'Depois que a conversa é compactada',
};
