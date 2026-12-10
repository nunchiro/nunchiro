// Built-in pages (web/src/pages): a bot's page in a centre tab, its list in the bot's detail, and its prompt bar.
declare module '../index' {
  interface AreaKeys {
    'pages.title': true;
    'pages.none': true;
    'pages.open': true;
    'pages.loading': true;
    'pages.change.new': true;
    'pages.change.changed': true;
    'pages.change.gone': true;
    'pages.brief.waiting': true;
    'pages.brief.loops': true;
    'pages.brief.overdue': true;
    'pages.brief.due': true;
    'pages.brief.failed': true;
    'pages.brief.counted': true;
    'pages.openBoard': true;
    'pages.ref.item': true;
    'pages.ref.loop': true;
    'pages.ref.link': true;
    'pages.ref.cardGone': true;
    'pages.needsYou': true;
    'pages.loops.none': true;
    'pages.loops.promise': true;
    'pages.loops.waiting': true;
    'pages.loops.due': true;
    'pages.fleet.none': true;
    'pages.ask.label': true;
    'pages.ask.send': true;
    'pages.ask.sent': true;
    'pages.ask.hint': true;
  }
}

export const en = {
  'pages.title': 'Pages',
  'pages.none': 'No page yet. A bot writes one with `nunchiro page put`.',
  'pages.open': 'Open page {title}',
  'pages.loading': 'Loading the page…',
  'pages.change.new': '{n} new',
  'pages.change.changed': '{n} changed',
  'pages.change.gone': '{n} gone',
  'pages.brief.waiting': 'Decisions waiting',
  'pages.brief.loops': 'Open loops',
  'pages.brief.overdue': '{n} overdue',
  'pages.brief.due': 'Routines due in 24 h',
  'pages.brief.failed': 'Routines that failed',
  'pages.brief.counted': 'Counted by Nunchiro',
  'pages.openBoard': 'Open the Board',
  'pages.ref.item': 'Open on the Board',
  'pages.ref.loop': 'Open the loops',
  'pages.ref.link': 'Open link',
  'pages.ref.cardGone': 'This card no longer waits.',
  'pages.needsYou': 'Needs you',
  'pages.loops.none': 'No open loop.',
  'pages.loops.promise': 'Promised to {who}',
  'pages.loops.waiting': 'Waiting for {who}',
  'pages.loops.due': 'Due {date}',
  'pages.fleet.none': 'No session is open.',
  'pages.ask.label': 'Ask {bot} about this page',
  'pages.ask.send': 'Send',
  'pages.ask.sent': 'Sent to {bot}.',
  'pages.ask.hint': 'Enter sends. Shift+Enter starts a new line.',
};

export const ko = {
  'pages.title': '페이지',
  'pages.none': '아직 페이지가 없습니다. 봇이 `nunchiro page put`으로 만듭니다.',
  'pages.open': '{title} 페이지 열기',
  'pages.loading': '페이지를 불러오는 중…',
  'pages.change.new': '새 항목 {n}',
  'pages.change.changed': '바뀐 항목 {n}',
  'pages.change.gone': '사라진 항목 {n}',
  'pages.brief.waiting': '대기 중인 결정',
  'pages.brief.loops': '열린 루프',
  'pages.brief.overdue': '기한 지남 {n}',
  'pages.brief.due': '24시간 안에 실행할 루틴',
  'pages.brief.failed': '실패한 루틴',
  'pages.brief.counted': 'Nunchiro가 셈',
  'pages.openBoard': '보드 열기',
  'pages.ref.item': '보드에서 열기',
  'pages.ref.loop': '루프 열기',
  'pages.ref.link': '링크 열기',
  'pages.ref.cardGone': '이 카드는 더 이상 기다리지 않습니다.',
  'pages.needsYou': '확인 필요',
  'pages.loops.none': '열린 루프가 없습니다.',
  'pages.loops.promise': '{who}에게 약속함',
  'pages.loops.waiting': '{who}의 답을 기다림',
  'pages.loops.due': '기한 {date}',
  'pages.fleet.none': '열린 세션이 없습니다.',
  'pages.ask.label': '이 페이지에 대해 {bot}에게 묻기',
  'pages.ask.send': '보내기',
  'pages.ask.sent': '{bot}에게 보냈습니다.',
  'pages.ask.hint': 'Enter로 보내고 Shift+Enter로 줄을 바꿉니다.',
};

export const ja = {
  'pages.title': 'ページ',
  'pages.none': 'まだページはありません。ボットが `nunchiro page put` で作ります。',
  'pages.open': 'ページ {title} を開く',
  'pages.loading': 'ページを読み込み中…',
  'pages.change.new': '新規 {n}',
  'pages.change.changed': '変更 {n}',
  'pages.change.gone': '削除 {n}',
  'pages.brief.waiting': '待っている判断',
  'pages.brief.loops': '未完了のループ',
  'pages.brief.overdue': '期限切れ {n}',
  'pages.brief.due': '24 時間以内のルーティン',
  'pages.brief.failed': '失敗したルーティン',
  'pages.brief.counted': 'Nunchiro が集計',
  'pages.openBoard': 'ボードを開く',
  'pages.ref.item': 'ボードで開く',
  'pages.ref.loop': 'ループを開く',
  'pages.ref.link': 'リンクを開く',
  'pages.ref.cardGone': 'このカードはもう待っていません。',
  'pages.needsYou': '要対応',
  'pages.loops.none': '未完了のループはありません。',
  'pages.loops.promise': '{who} への約束',
  'pages.loops.waiting': '{who} を待っています',
  'pages.loops.due': '期限 {date}',
  'pages.fleet.none': '開いているセッションはありません。',
  'pages.ask.label': 'このページについて {bot} に聞く',
  'pages.ask.send': '送信',
  'pages.ask.sent': '{bot} に送りました。',
  'pages.ask.hint': 'Enter で送信、Shift+Enter で改行。',
};

export const zhHans = {
  'pages.title': '页面',
  'pages.none': '还没有页面。机器人用 `nunchiro page put` 写入。',
  'pages.open': '打开页面 {title}',
  'pages.loading': '正在加载页面…',
  'pages.change.new': '新增 {n}',
  'pages.change.changed': '变更 {n}',
  'pages.change.gone': '移除 {n}',
  'pages.brief.waiting': '待处理的决定',
  'pages.brief.loops': '未完成的事项',
  'pages.brief.overdue': '逾期 {n}',
  'pages.brief.due': '24 小时内到期的例行任务',
  'pages.brief.failed': '失败的例行任务',
  'pages.brief.counted': '由 Nunchiro 统计',
  'pages.openBoard': '打开看板',
  'pages.ref.item': '在看板中打开',
  'pages.ref.loop': '打开事项',
  'pages.ref.link': '打开链接',
  'pages.ref.cardGone': '这张卡片已不再等待。',
  'pages.needsYou': '需要你',
  'pages.loops.none': '没有未完成的事项。',
  'pages.loops.promise': '已答应 {who}',
  'pages.loops.waiting': '等待 {who}',
  'pages.loops.due': '到期 {date}',
  'pages.fleet.none': '没有打开的会话。',
  'pages.ask.label': '就此页面询问 {bot}',
  'pages.ask.send': '发送',
  'pages.ask.sent': '已发送给 {bot}。',
  'pages.ask.hint': '按 Enter 发送，Shift+Enter 换行。',
};

export const zhHant = {
  'pages.title': '頁面',
  'pages.none': '還沒有頁面。機器人用 `nunchiro page put` 寫入。',
  'pages.open': '開啟頁面 {title}',
  'pages.loading': '正在載入頁面…',
  'pages.change.new': '新增 {n}',
  'pages.change.changed': '變更 {n}',
  'pages.change.gone': '移除 {n}',
  'pages.brief.waiting': '待處理的決定',
  'pages.brief.loops': '未完成的事項',
  'pages.brief.overdue': '逾期 {n}',
  'pages.brief.due': '24 小時內到期的例行任務',
  'pages.brief.failed': '失敗的例行任務',
  'pages.brief.counted': '由 Nunchiro 統計',
  'pages.openBoard': '開啟看板',
  'pages.ref.item': '在看板中開啟',
  'pages.ref.loop': '開啟事項',
  'pages.ref.link': '開啟連結',
  'pages.ref.cardGone': '這張卡片已不再等待。',
  'pages.needsYou': '需要你',
  'pages.loops.none': '沒有未完成的事項。',
  'pages.loops.promise': '已答應 {who}',
  'pages.loops.waiting': '等待 {who}',
  'pages.loops.due': '到期 {date}',
  'pages.fleet.none': '沒有開啟的工作階段。',
  'pages.ask.label': '就此頁面詢問 {bot}',
  'pages.ask.send': '傳送',
  'pages.ask.sent': '已傳送給 {bot}。',
  'pages.ask.hint': '按 Enter 傳送，Shift+Enter 換行。',
};

export const es = {
  'pages.title': 'Páginas',
  'pages.none': 'Aún no hay páginas. Un bot escribe una con `nunchiro page put`.',
  'pages.open': 'Abrir la página {title}',
  'pages.loading': 'Cargando la página…',
  'pages.change.new': '{n} nuevos',
  'pages.change.changed': '{n} cambiados',
  'pages.change.gone': '{n} quitados',
  'pages.brief.waiting': 'Decisiones pendientes',
  'pages.brief.loops': 'Pendientes abiertos',
  'pages.brief.overdue': '{n} vencidos',
  'pages.brief.due': 'Rutinas en las próximas 24 h',
  'pages.brief.failed': 'Rutinas fallidas',
  'pages.brief.counted': 'Contado por Nunchiro',
  'pages.openBoard': 'Abrir el tablero',
  'pages.ref.item': 'Abrir en el tablero',
  'pages.ref.loop': 'Abrir los pendientes',
  'pages.ref.link': 'Abrir enlace',
  'pages.ref.cardGone': 'Esta tarjeta ya no espera.',
  'pages.needsYou': 'Te necesita',
  'pages.loops.none': 'No hay pendientes abiertos.',
  'pages.loops.promise': 'Prometido a {who}',
  'pages.loops.waiting': 'Esperando a {who}',
  'pages.loops.due': 'Vence {date}',
  'pages.fleet.none': 'No hay sesiones abiertas.',
  'pages.ask.label': 'Preguntar a {bot} sobre esta página',
  'pages.ask.send': 'Enviar',
  'pages.ask.sent': 'Enviado a {bot}.',
  'pages.ask.hint': 'Enter envía. Mayús+Enter añade una línea.',
};

export const fr = {
  'pages.title': 'Pages',
  'pages.none': 'Pas encore de page. Un bot en écrit une avec `nunchiro page put`.',
  'pages.open': 'Ouvrir la page {title}',
  'pages.loading': 'Chargement de la page…',
  'pages.change.new': '{n} nouveaux',
  'pages.change.changed': '{n} modifiés',
  'pages.change.gone': '{n} retirés',
  'pages.brief.waiting': 'Décisions en attente',
  'pages.brief.loops': 'Suivis ouverts',
  'pages.brief.overdue': '{n} en retard',
  'pages.brief.due': 'Routines dans les 24 h',
  'pages.brief.failed': 'Routines en échec',
  'pages.brief.counted': 'Compté par Nunchiro',
  'pages.openBoard': 'Ouvrir le tableau',
  'pages.ref.item': 'Ouvrir dans le tableau',
  'pages.ref.loop': 'Ouvrir les suivis',
  'pages.ref.link': 'Ouvrir le lien',
  'pages.ref.cardGone': 'Cette carte n’attend plus.',
  'pages.needsYou': 'À traiter',
  'pages.loops.none': 'Aucun suivi ouvert.',
  'pages.loops.promise': 'Promis à {who}',
  'pages.loops.waiting': 'En attente de {who}',
  'pages.loops.due': 'Échéance {date}',
  'pages.fleet.none': 'Aucune session ouverte.',
  'pages.ask.label': 'Demander à {bot} à propos de cette page',
  'pages.ask.send': 'Envoyer',
  'pages.ask.sent': 'Envoyé à {bot}.',
  'pages.ask.hint': 'Entrée envoie. Maj+Entrée passe à la ligne.',
};

export const pt = {
  'pages.title': 'Páginas',
  'pages.none': 'Ainda não há páginas. Um bot escreve uma com `nunchiro page put`.',
  'pages.open': 'Abrir a página {title}',
  'pages.loading': 'Carregando a página…',
  'pages.change.new': '{n} novos',
  'pages.change.changed': '{n} alterados',
  'pages.change.gone': '{n} removidos',
  'pages.brief.waiting': 'Decisões aguardando',
  'pages.brief.loops': 'Pendências abertas',
  'pages.brief.overdue': '{n} atrasadas',
  'pages.brief.due': 'Rotinas nas próximas 24 h',
  'pages.brief.failed': 'Rotinas que falharam',
  'pages.brief.counted': 'Contado pelo Nunchiro',
  'pages.openBoard': 'Abrir o quadro',
  'pages.ref.item': 'Abrir no quadro',
  'pages.ref.loop': 'Abrir as pendências',
  'pages.ref.link': 'Abrir link',
  'pages.ref.cardGone': 'Este cartão não aguarda mais.',
  'pages.needsYou': 'Precisa de você',
  'pages.loops.none': 'Nenhuma pendência aberta.',
  'pages.loops.promise': 'Prometido a {who}',
  'pages.loops.waiting': 'Aguardando {who}',
  'pages.loops.due': 'Vence {date}',
  'pages.fleet.none': 'Nenhuma sessão aberta.',
  'pages.ask.label': 'Perguntar a {bot} sobre esta página',
  'pages.ask.send': 'Enviar',
  'pages.ask.sent': 'Enviado a {bot}.',
  'pages.ask.hint': 'Enter envia. Shift+Enter quebra a linha.',
};
