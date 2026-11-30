// Ticket 1039 (mockup docs/design/chat-theme-1121/index.html): the Chat colours row on Settings > Appearance. English only
// (owner 11-21): the other languages show these in English until their one pass before the public release. The row is not
// a search field yet: a field needs search words in all 8 languages (settings-search-all-languages.spec.ts), so it joins
// FIELDS (features/builtin.ts) with that pass.
declare module '../index' {
  interface AreaKeys {
    'chatColours.title': true;
    'chatColours.desc': true;
    'chatColours.accents': true;
    'chatColours.plain': true;
    'chatAccent.title': true;
    'chatAccent.desc': true;
    'chatAccent.s0': true;
    'chatAccent.s1': true;
    'chatAccent.s2': true;
    'chatAccent.s3': true;
    'chatAccent.s4': true;
    'chatAccent.s5': true;
    'chatAccent.s6': true;
  }
}

export const en = {
  'chatColours.title': 'Chat colours',
  'chatColours.desc': 'Headings, bold, code, file paths, links and tool names in a chat take theme colours. Plain turns this off.',
  'chatColours.accents': 'Theme accents',
  'chatColours.plain': 'Plain',
  'chatAccent.title': 'Chat accent',
  'chatAccent.desc': 'The theme colour for headings and bold in a chat. Code and links keep their own colours. Off while Chat colours is Plain.',
  'chatAccent.s0': 'Theme colour',
  'chatAccent.s1': 'Red',
  'chatAccent.s2': 'Green',
  'chatAccent.s3': 'Yellow',
  'chatAccent.s4': 'Blue',
  'chatAccent.s5': 'Magenta',
  'chatAccent.s6': 'Cyan',
};

export const ko = {
  'chatColours.title': '채팅 색상',
  'chatColours.desc': '채팅의 제목, 굵은 글씨, 코드, 파일 경로, 링크, 도구 이름에 테마 색상을 씁니다. 기본을 고르면 꺼집니다.',
  'chatColours.accents': '테마 강조색',
  'chatColours.plain': '기본',
  'chatAccent.title': '채팅 강조색',
  'chatAccent.desc': '채팅의 제목과 굵은 글씨에 쓰는 테마 색상입니다. 코드와 링크는 자체 색상을 유지합니다. 채팅 색상이 기본이면 꺼집니다.',
  'chatAccent.s0': '테마 색상',
  'chatAccent.s1': '빨강',
  'chatAccent.s2': '초록',
  'chatAccent.s3': '노랑',
  'chatAccent.s4': '파랑',
  'chatAccent.s5': '자홍',
  'chatAccent.s6': '청록',
};

export const ja = {
  'chatColours.title': 'チャットの色',
  'chatColours.desc': 'チャット内の見出し、太字、コード、ファイルパス、リンク、ツール名にテーマの色を使います。「プレーン」でオフになります。',
  'chatColours.accents': 'テーマのアクセント',
  'chatColours.plain': 'プレーン',
  'chatAccent.title': 'チャットのアクセント',
  'chatAccent.desc': 'チャットの見出しと太字に使うテーマの色。コードとリンクはそれぞれの色のままです。チャットの色が「プレーン」の間はオフです。',
  'chatAccent.s0': 'テーマの色',
  'chatAccent.s1': '赤',
  'chatAccent.s2': '緑',
  'chatAccent.s3': '黄',
  'chatAccent.s4': '青',
  'chatAccent.s5': 'マゼンタ',
  'chatAccent.s6': 'シアン',
};

export const zhHans = {
  'chatColours.title': '聊天颜色',
  'chatColours.desc': '聊天中的标题、粗体、代码、文件路径、链接和工具名称使用主题颜色。选择“朴素”则关闭。',
  'chatColours.accents': '主题强调色',
  'chatColours.plain': '朴素',
  'chatAccent.title': '聊天强调色',
  'chatAccent.desc': '聊天中标题和粗体使用的主题颜色。代码和链接保留各自的颜色。“聊天颜色”为“朴素”时不生效。',
  'chatAccent.s0': '主题颜色',
  'chatAccent.s1': '红色',
  'chatAccent.s2': '绿色',
  'chatAccent.s3': '黄色',
  'chatAccent.s4': '蓝色',
  'chatAccent.s5': '洋红色',
  'chatAccent.s6': '青色',
};

export const zhHant = {
  'chatColours.title': '聊天顏色',
  'chatColours.desc': '聊天中的標題、粗體、程式碼、檔案路徑、連結和工具名稱會套用主題顏色。選「單色」則關閉此功能。',
  'chatColours.accents': '主題強調色',
  'chatColours.plain': '單色',
  'chatAccent.title': '聊天強調色',
  'chatAccent.desc': '聊天中標題和粗體使用的主題顏色。程式碼和連結保留各自的顏色。「聊天顏色」為「單色」時關閉。',
  'chatAccent.s0': '主題顏色',
  'chatAccent.s1': '紅色',
  'chatAccent.s2': '綠色',
  'chatAccent.s3': '黃色',
  'chatAccent.s4': '藍色',
  'chatAccent.s5': '洋紅色',
  'chatAccent.s6': '青色',
};

export const es = {
  'chatColours.title': 'Colores del chat',
  'chatColours.desc': 'Los encabezados, la negrita, el código, las rutas de archivo, los enlaces y los nombres de herramientas de un chat usan los colores del tema. Sencillo lo desactiva.',
  'chatColours.accents': 'Acentos del tema',
  'chatColours.plain': 'Sencillo',
  'chatAccent.title': 'Acento del chat',
  'chatAccent.desc': 'El color del tema para los encabezados y la negrita de un chat. El código y los enlaces conservan sus propios colores. Desactivado mientras Colores del chat esté en Sencillo.',
  'chatAccent.s0': 'Color del tema',
  'chatAccent.s1': 'Rojo',
  'chatAccent.s2': 'Verde',
  'chatAccent.s3': 'Amarillo',
  'chatAccent.s4': 'Azul',
  'chatAccent.s5': 'Magenta',
  'chatAccent.s6': 'Cian',
};

export const fr = {
  'chatColours.title': 'Couleurs de la conversation',
  'chatColours.desc': 'Les titres, le gras, le code, les chemins de fichiers, les liens et les noms d’outils d’une conversation prennent les couleurs du thème. Sobre désactive cela.',
  'chatColours.accents': 'Accents du thème',
  'chatColours.plain': 'Sobre',
  'chatAccent.title': 'Accent de la conversation',
  'chatAccent.desc': 'La couleur du thème pour les titres et le gras d’une conversation. Le code et les liens gardent leurs propres couleurs. Inactif quand Couleurs de la conversation est sur Sobre.',
  'chatAccent.s0': 'Couleur du thème',
  'chatAccent.s1': 'Rouge',
  'chatAccent.s2': 'Vert',
  'chatAccent.s3': 'Jaune',
  'chatAccent.s4': 'Bleu',
  'chatAccent.s5': 'Magenta',
  'chatAccent.s6': 'Cyan',
};

export const pt = {
  'chatColours.title': 'Cores da conversa',
  'chatColours.desc': 'Títulos, negrito, código, caminhos de arquivo, links e nomes de ferramentas numa conversa usam as cores do tema. Simples desliga isso.',
  'chatColours.accents': 'Destaques do tema',
  'chatColours.plain': 'Simples',
  'chatAccent.title': 'Destaque da conversa',
  'chatAccent.desc': 'A cor do tema para títulos e negrito numa conversa. Código e links mantêm as próprias cores. Desligado enquanto Cores da conversa estiver em Simples.',
  'chatAccent.s0': 'Cor do tema',
  'chatAccent.s1': 'Vermelho',
  'chatAccent.s2': 'Verde',
  'chatAccent.s3': 'Amarelo',
  'chatAccent.s4': 'Azul',
  'chatAccent.s5': 'Magenta',
  'chatAccent.s6': 'Ciano',
};
