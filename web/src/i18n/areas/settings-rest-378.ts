// Ticket 378 (설정 나머지): the lines the remaining Settings gaps needed, in all 8 languages.
declare module '../index' {
  interface AreaKeys extends Record<keyof typeof en, true> {}
}

export const en = {
  'settings.extensions.mcpNeed': 'Type a name and a command to add a server.',
};

export const ko = {
  'settings.extensions.mcpNeed': '서버를 추가하려면 이름과 명령을 입력하세요.',
};

export const ja = {
  'settings.extensions.mcpNeed': 'サーバーを追加するには、名前とコマンドを入力してください。',
};

export const zhHans = {
  'settings.extensions.mcpNeed': '要添加服务器，请输入名称和命令。',
};

export const zhHant = {
  'settings.extensions.mcpNeed': '若要新增伺服器，請輸入名稱和指令。',
};

export const es = {
  'settings.extensions.mcpNeed': 'Escribe un nombre y un comando para añadir un servidor.',
};

export const fr = {
  'settings.extensions.mcpNeed': 'Saisissez un nom et une commande pour ajouter un serveur.',
};

export const pt = {
  'settings.extensions.mcpNeed': 'Digite um nome e um comando para adicionar um servidor.',
};
