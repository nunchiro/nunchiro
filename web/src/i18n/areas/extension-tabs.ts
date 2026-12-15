// Settings > Extensions: its four tabs, which agents get an item, and the restart notice after an MCP change.
declare module '../index' {
  interface AreaKeys {
    'extTabs.label': true;
    'extTabs.skills': true;
    'extTabs.hooks': true;
    'extTabs.plugins': true;
    'extTabs.mcp': true;
    'extTabs.reach': true;
    'extTabs.reachPart': true;
    'extTabs.reachNone': true;
    'extTabs.legend': true;
    'extTabs.skillsLede': true;
    'extTabs.hooksLede': true;
    'extTabs.pluginsLede': true;
    'extTabs.skillsEmpty': true;
    'extTabs.hooksEmpty': true;
    'extTabs.pluginsEmpty': true;
    'extTabs.ownPlugins': true;
    'extTabs.agyMcp': true;
    'extTabs.restartKeep': true;
    'extTabs.removed': true;
    'extTabs.restartWithout': true;
  }
}
export const en = {
  'extTabs.label': 'Extension types',
  'extTabs.skills': 'Skills',
  'extTabs.hooks': 'Hooks',
  'extTabs.plugins': 'Agent plugins',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': 'Works with: {names}',
  'extTabs.reachPart': 'In part: {names}',
  'extTabs.reachNone': 'Not with: {names}',
  'extTabs.legend': 'The dots show which agents get an item. Full: yes. Half: in part, or only in some cases. Empty: no.',
  'extTabs.skillsLede': 'Skills you add here. Each one is a folder of plain files inside the extensions folder. To make one, press “New skill”. A new one stays off until you turn it on.',
  'extTabs.hooksLede': 'Hooks you add here. Each one is a folder of plain files inside the extensions folder. To make one, press “New hook”. A new one stays off until you turn it on.',
  'extTabs.pluginsLede': 'Claude plugin folders in the extensions folder that hold more than skills alone or hooks alone. A new one stays off until you turn it on. Plugins you install inside Claude or Codex are managed there and are not listed here.',
  'extTabs.skillsEmpty': 'You have not added any skills yet. Items in the folders of your agents (for example ~/.claude) are not listed here.',
  'extTabs.hooksEmpty': 'You have not added any hooks yet. Items in the folders of your agents (for example ~/.claude) are not listed here.',
  'extTabs.pluginsEmpty': 'You have no plugin folders yet.',
  'extTabs.ownPlugins': 'Plugins made for Nunchiro have their own page.',
  'extTabs.agyMcp': 'Antigravity’s own MCP settings are not read here.',
  'extTabs.restartKeep': 'Restart & keep',
  'extTabs.removed': 'Removed {name}. A running session that already has it keeps it until it restarts.',
  'extTabs.restartWithout': 'Restart {name} without it',
};
export const ko = {
  'extTabs.label': '확장 종류',
  'extTabs.skills': '스킬',
  'extTabs.hooks': '훅',
  'extTabs.plugins': '에이전트 플러그인',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': '사용 가능: {names}',
  'extTabs.reachPart': '일부만: {names}',
  'extTabs.reachNone': '사용 불가: {names}',
  'extTabs.legend': '점은 어느 에이전트가 항목을 받는지 보여 줍니다. 채움: 받음. 반: 일부만 또는 특정 경우에만. 빈 점: 받지 않음.',
  'extTabs.skillsLede': '여기에 추가한 스킬입니다. 각각은 확장 폴더 안의 일반 파일 폴더입니다. 만들려면 “새 스킬”을 누르세요. 새 항목은 켜기 전까지 꺼져 있습니다.',
  'extTabs.hooksLede': '여기에 추가한 훅입니다. 각각은 확장 폴더 안의 일반 파일 폴더입니다. 만들려면 “새 훅”을 누르세요. 새 항목은 켜기 전까지 꺼져 있습니다.',
  'extTabs.pluginsLede': '확장 폴더에 있는 Claude 플러그인 폴더 중 스킬만 또는 훅만 담긴 것이 아닌 폴더입니다. 새 항목은 켜기 전까지 꺼져 있습니다. Claude나 Codex 안에서 설치한 플러그인은 그곳에서 관리하며 여기에 표시되지 않습니다.',
  'extTabs.skillsEmpty': '아직 추가한 스킬이 없습니다. 에이전트 폴더(예: ~/.claude)의 항목은 여기에 표시되지 않습니다.',
  'extTabs.hooksEmpty': '아직 추가한 훅이 없습니다. 에이전트 폴더(예: ~/.claude)의 항목은 여기에 표시되지 않습니다.',
  'extTabs.pluginsEmpty': '아직 플러그인 폴더가 없습니다.',
  'extTabs.ownPlugins': 'Nunchiro용 플러그인은 별도 페이지에 있습니다.',
  'extTabs.agyMcp': 'Antigravity 자체의 MCP 설정은 여기에서 읽지 않습니다.',
  'extTabs.restartKeep': '다시 시작하고 유지',
  'extTabs.removed': '{name}을(를) 삭제했습니다. 이미 이 서버를 가진 실행 중 세션은 다시 시작할 때까지 계속 사용합니다.',
  'extTabs.restartWithout': '이 서버를 빼고 {name} 다시 시작',
};
export const ja = {
  'extTabs.label': '拡張機能の種類',
  'extTabs.skills': 'スキル',
  'extTabs.hooks': 'フック',
  'extTabs.plugins': 'エージェントのプラグイン',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': '対応：{names}',
  'extTabs.reachPart': '一部のみ：{names}',
  'extTabs.reachNone': '非対応：{names}',
  'extTabs.legend': '点は、どのエージェントが項目を受け取るかを示します。塗り：受け取る。半分：一部のみ、または条件付き。空：受け取らない。',
  'extTabs.skillsLede': 'ここに追加したスキルです。それぞれは拡張機能フォルダー内の通常ファイルのフォルダーです。作るには「新しいスキル」を押します。新しいものはオンにするまでオフです。',
  'extTabs.hooksLede': 'ここに追加したフックです。それぞれは拡張機能フォルダー内の通常ファイルのフォルダーです。作るには「新しいフック」を押します。新しいものはオンにするまでオフです。',
  'extTabs.pluginsLede': '拡張機能フォルダー内の Claude プラグインフォルダーのうち、スキルだけ、またはフックだけではないものです。新しいものはオンにするまでオフです。Claude や Codex の中でインストールしたプラグインはそちらで管理し、ここには表示されません。',
  'extTabs.skillsEmpty': 'まだスキルを追加していません。エージェントのフォルダー（例：~/.claude）の項目はここに表示されません。',
  'extTabs.hooksEmpty': 'まだフックを追加していません。エージェントのフォルダー（例：~/.claude）の項目はここに表示されません。',
  'extTabs.pluginsEmpty': 'プラグインフォルダーはまだありません。',
  'extTabs.ownPlugins': 'Nunchiro 向けのプラグインは専用のページにあります。',
  'extTabs.agyMcp': 'Antigravity 独自の MCP 設定はここでは読み込みません。',
  'extTabs.restartKeep': '再起動して保持',
  'extTabs.removed': '{name} を削除しました。すでに読み込んでいる実行中のセッションは再起動するまで使い続けます。',
  'extTabs.restartWithout': '{name} を再起動して取り除く',
};
export const zhHans = {
  'extTabs.label': '扩展类型',
  'extTabs.skills': '技能',
  'extTabs.hooks': '钩子',
  'extTabs.plugins': '代理插件',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': '适用于：{names}',
  'extTabs.reachPart': '部分适用：{names}',
  'extTabs.reachNone': '不适用于：{names}',
  'extTabs.legend': '圆点表示哪些代理会获得该项。实心：是。半心：部分获得，或仅在某些情况下。空心：否。',
  'extTabs.skillsLede': '你在这里添加的技能。每一项都是扩展文件夹中的一个纯文件文件夹。要创建，请按“新建技能”。新项目在你开启前保持关闭。',
  'extTabs.hooksLede': '你在这里添加的钩子。每一项都是扩展文件夹中的一个纯文件文件夹。要创建，请按“新建钩子”。新项目在你开启前保持关闭。',
  'extTabs.pluginsLede': '扩展文件夹中的 Claude 插件文件夹，且内容不只是技能或只是钩子。新项目在你开启前保持关闭。在 Claude 或 Codex 内安装的插件在那里管理，不会列在此处。',
  'extTabs.skillsEmpty': '你还没有添加任何技能。代理文件夹（例如 ~/.claude）中的项目不会列在此处。',
  'extTabs.hooksEmpty': '你还没有添加任何钩子。代理文件夹（例如 ~/.claude）中的项目不会列在此处。',
  'extTabs.pluginsEmpty': '还没有插件文件夹。',
  'extTabs.ownPlugins': '为 Nunchiro 制作的插件有单独的页面。',
  'extTabs.agyMcp': '此处不读取 Antigravity 自身的 MCP 设置。',
  'extTabs.restartKeep': '重启并保留',
  'extTabs.removed': '已移除 {name}。已加载它的运行中会话在重启前仍会保留它。',
  'extTabs.restartWithout': '重启 {name} 以移除它',
};
export const zhHant = {
  'extTabs.label': '擴充功能類型',
  'extTabs.skills': '技能',
  'extTabs.hooks': '掛鉤',
  'extTabs.plugins': '代理外掛',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': '適用於：{names}',
  'extTabs.reachPart': '部分適用：{names}',
  'extTabs.reachNone': '不適用於：{names}',
  'extTabs.legend': '圓點表示哪些代理會取得該項目。實心：是。半心：部分取得，或僅在某些情況下。空心：否。',
  'extTabs.skillsLede': '你在這裡新增的技能。每一項都是擴充功能資料夾中的一個純檔案資料夾。要建立，請按「新增技能」。新項目在你開啟前保持關閉。',
  'extTabs.hooksLede': '你在這裡新增的掛鉤。每一項都是擴充功能資料夾中的一個純檔案資料夾。要建立，請按「新增掛鉤」。新項目在你開啟前保持關閉。',
  'extTabs.pluginsLede': '擴充功能資料夾中的 Claude 外掛資料夾，且內容不只是技能或只是掛鉤。新項目在你開啟前保持關閉。在 Claude 或 Codex 內安裝的外掛在那裡管理，不會列在此處。',
  'extTabs.skillsEmpty': '你尚未新增任何技能。代理資料夾（例如 ~/.claude）中的項目不會列在此處。',
  'extTabs.hooksEmpty': '你尚未新增任何掛鉤。代理資料夾（例如 ~/.claude）中的項目不會列在此處。',
  'extTabs.pluginsEmpty': '尚無外掛資料夾。',
  'extTabs.ownPlugins': '為 Nunchiro 製作的外掛有獨立的頁面。',
  'extTabs.agyMcp': '此處不讀取 Antigravity 本身的 MCP 設定。',
  'extTabs.restartKeep': '重新啟動並保留',
  'extTabs.removed': '已移除 {name}。已載入它的執行中工作階段在重新啟動前仍會保留它。',
  'extTabs.restartWithout': '重新啟動 {name} 以移除它',
};
export const es = {
  'extTabs.label': 'Tipos de extensiones',
  'extTabs.skills': 'Skills',
  'extTabs.hooks': 'Hooks',
  'extTabs.plugins': 'Plugins del agente',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': 'Funciona con: {names}',
  'extTabs.reachPart': 'En parte: {names}',
  'extTabs.reachNone': 'No funciona con: {names}',
  'extTabs.legend': 'Los puntos indican qué agentes reciben cada elemento. Lleno: sí. Medio: en parte o solo en algunos casos. Vacío: no.',
  'extTabs.skillsLede': 'Los skills que añades aquí. Cada uno es una carpeta de archivos normales dentro de la carpeta de extensiones. Para crear uno, pulsa “Nuevo skill”. Uno nuevo queda desactivado hasta que lo actives.',
  'extTabs.hooksLede': 'Los hooks que añades aquí. Cada uno es una carpeta de archivos normales dentro de la carpeta de extensiones. Para crear uno, pulsa “Nuevo hook”. Uno nuevo queda desactivado hasta que lo actives.',
  'extTabs.pluginsLede': 'Carpetas de plugins de Claude en la carpeta de extensiones que contienen algo más que solo skills o solo hooks. Una nueva queda desactivada hasta que la actives. Los plugins que instalas dentro de Claude o Codex se gestionan allí y no aparecen aquí.',
  'extTabs.skillsEmpty': 'Aún no has añadido ningún skill. Los elementos de las carpetas de tus agentes (por ejemplo ~/.claude) no aparecen aquí.',
  'extTabs.hooksEmpty': 'Aún no has añadido ningún hook. Los elementos de las carpetas de tus agentes (por ejemplo ~/.claude) no aparecen aquí.',
  'extTabs.pluginsEmpty': 'Aún no tienes carpetas de plugins.',
  'extTabs.ownPlugins': 'Los plugins hechos para Nunchiro tienen su propia página.',
  'extTabs.agyMcp': 'La configuración MCP propia de Antigravity no se lee aquí.',
  'extTabs.restartKeep': 'Reiniciar y conservar',
  'extTabs.removed': 'Se quitó {name}. Una sesión en curso que ya lo tiene lo conserva hasta su reinicio.',
  'extTabs.restartWithout': 'Reiniciar {name} sin él',
};
export const fr = {
  'extTabs.label': 'Types d’extensions',
  'extTabs.skills': 'Skills',
  'extTabs.hooks': 'Hooks',
  'extTabs.plugins': 'Plugins d’agent',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': 'Fonctionne avec : {names}',
  'extTabs.reachPart': 'En partie : {names}',
  'extTabs.reachNone': 'Pas avec : {names}',
  'extTabs.legend': 'Les points montrent quels agents reçoivent un élément. Plein : oui. Demi : en partie, ou dans certains cas seulement. Vide : non.',
  'extTabs.skillsLede': 'Les skills que vous ajoutez ici. Chacun est un dossier de fichiers ordinaires dans le dossier des extensions. Pour en créer un, appuyez sur « Nouveau skill ». Un nouveau reste désactivé jusqu’à ce que vous l’activiez.',
  'extTabs.hooksLede': 'Les hooks que vous ajoutez ici. Chacun est un dossier de fichiers ordinaires dans le dossier des extensions. Pour en créer un, appuyez sur « Nouveau hook ». Un nouveau reste désactivé jusqu’à ce que vous l’activiez.',
  'extTabs.pluginsLede': 'Dossiers de plugins Claude du dossier des extensions qui contiennent plus que des skills seules ou des hooks seuls. Un nouveau reste désactivé jusqu’à ce que vous l’activiez. Les plugins installés dans Claude ou Codex se gèrent là-bas et ne sont pas listés ici.',
  'extTabs.skillsEmpty': 'Vous n’avez pas encore ajouté de skill. Les éléments des dossiers de vos agents (par exemple ~/.claude) ne sont pas listés ici.',
  'extTabs.hooksEmpty': 'Vous n’avez pas encore ajouté de hook. Les éléments des dossiers de vos agents (par exemple ~/.claude) ne sont pas listés ici.',
  'extTabs.pluginsEmpty': 'Vous n’avez pas encore de dossier de plugin.',
  'extTabs.ownPlugins': 'Les plugins faits pour Nunchiro ont leur propre page.',
  'extTabs.agyMcp': 'Les réglages MCP propres à Antigravity ne sont pas lus ici.',
  'extTabs.restartKeep': 'Redémarrer et garder',
  'extTabs.removed': '{name} retiré. Une session en cours qui l’a déjà le garde jusqu’à son redémarrage.',
  'extTabs.restartWithout': 'Redémarrer {name} sans ce serveur',
};
export const pt = {
  'extTabs.label': 'Tipos de extensões',
  'extTabs.skills': 'Skills',
  'extTabs.hooks': 'Hooks',
  'extTabs.plugins': 'Plugins do agente',
  'extTabs.mcp': 'MCP',
  'extTabs.reach': 'Funciona com: {names}',
  'extTabs.reachPart': 'Em parte: {names}',
  'extTabs.reachNone': 'Não funciona com: {names}',
  'extTabs.legend': 'Os pontos mostram quais agentes recebem um item. Cheio: sim. Meio: em parte ou só em alguns casos. Vazio: não.',
  'extTabs.skillsLede': 'Os skills que você adiciona aqui. Cada um é uma pasta de arquivos comuns dentro da pasta de extensões. Para criar um, pressione “Novo skill”. Um novo fica desativado até você ativá-lo.',
  'extTabs.hooksLede': 'Os hooks que você adiciona aqui. Cada um é uma pasta de arquivos comuns dentro da pasta de extensões. Para criar um, pressione “Novo hook”. Um novo fica desativado até você ativá-lo.',
  'extTabs.pluginsLede': 'Pastas de plugins do Claude na pasta de extensões que têm mais do que apenas skills ou apenas hooks. Uma nova fica desativada até você ativá-la. Plugins instalados dentro do Claude ou do Codex são gerenciados lá e não aparecem aqui.',
  'extTabs.skillsEmpty': 'Você ainda não adicionou nenhum skill. Itens nas pastas dos seus agentes (por exemplo ~/.claude) não aparecem aqui.',
  'extTabs.hooksEmpty': 'Você ainda não adicionou nenhum hook. Itens nas pastas dos seus agentes (por exemplo ~/.claude) não aparecem aqui.',
  'extTabs.pluginsEmpty': 'Você ainda não tem pastas de plugins.',
  'extTabs.ownPlugins': 'Os plugins feitos para o Nunchiro têm a própria página.',
  'extTabs.agyMcp': 'As configurações de MCP do próprio Antigravity não são lidas aqui.',
  'extTabs.restartKeep': 'Reiniciar e manter',
  'extTabs.removed': '{name} removido. Uma sessão em execução que já o tem o mantém até reiniciar.',
  'extTabs.restartWithout': 'Reiniciar {name} sem ele',
};
