// Ticket 1099 (feature cohesion, mockup docs/design/cohesion-1099): the palette rows for places that had none, the
// session's notification level as commands, and the new-tab list's Agent settings row. English only until ticket 1035.
declare module '../index' {
  interface AreaKeys {
    'coh.cmd.usagePage': true;
    'coh.cmd.teamPage': true;
    'coh.cmd.assistantsPage': true;
    'coh.cmd.keysSheet': true;
    'coh.cmd.decisions': true;
    'coh.cmd.schedules': true;
    'coh.cmd.scheduleNew': true;
    'coh.cmd.context': true;
    'coh.cmd.alerts.all': true;
    'coh.cmd.alerts.waiting': true;
    'coh.cmd.alerts.off': true;
    'coh.newtab.settingsWhere': true;
    'coh.schedule.add': true;
    'lead.note.session_empty_closed': true;
    'lead.note.session_closed': true;
    'lead.note.session_close_no': true;
    'sessionClose.title': true;
    'sessionClose.yes': true;
    'sessionClose.onCard': true;
    'lead.note.cap_yes': true;
    'lead.note.cap_no': true;
    'lead.note.role_yes': true;
    'lead.note.role_no': true;
  }
}

export const en = {
  // No word "settings" in these: a query for it finds Open settings first (palette-names.spec).
  'coh.cmd.usagePage': 'Open the Usage page',
  'coh.cmd.teamPage': 'Open the Team page (how this place works, teammates)',
  'coh.cmd.assistantsPage': 'Open the Assistants page',
  'coh.cmd.keysSheet': 'Show every keyboard shortcut',
  'coh.cmd.decisions': 'Open Decisions',
  'coh.cmd.schedules': 'Open Schedules',
  'coh.cmd.scheduleNew': 'New schedule…',
  'coh.cmd.context': 'Open Context',
  'coh.cmd.alerts.all': 'Alerts for this session: all',
  'coh.cmd.alerts.waiting': 'Alerts for this session: only when it waits for you',
  'coh.cmd.alerts.off': 'Alerts for this session: off',
  'coh.newtab.settingsWhere': 'Settings > Providers',
  'coh.schedule.add': 'New schedule',
  // The lead's notes about the sessions it closed.
  'lead.note.session_empty_closed': 'The lead closed empty session {name}',
  'lead.note.session_closed': 'You closed {name}',
  'lead.note.session_close_no': 'You said not now to closing {name}',
  'sessionClose.title': 'Close {label}',
  'sessionClose.yes': 'Close',
  'sessionClose.onCard': 'Close it from its card in Decisions',
  // The room lines after the live-seat card's and the role card's answers (sessions.rs team notes; {name} is the cap or the role).
  // The live-seat card is gone (one writer per task); its two lines stay so older room logs still read.
  'lead.note.cap_yes': 'You changed the live seats to {name}',
  'lead.note.cap_no': 'You said not now to {name} live seats',
  'lead.note.role_yes': 'You added the role {name}',
  'lead.note.role_no': 'You said not now to the role {name}',
};

export const ko = {
  'coh.cmd.usagePage': '사용량 페이지 열기',
  'coh.cmd.teamPage': '팀 페이지 열기(이곳의 운영 방식, 팀원)',
  'coh.cmd.assistantsPage': '비서 페이지 열기',
  'coh.cmd.keysSheet': '모든 키보드 단축키 보기',
  'coh.cmd.decisions': '결정 열기',
  'coh.cmd.schedules': '예약 열기',
  'coh.cmd.scheduleNew': '새 예약…',
  'coh.cmd.context': '컨텍스트 열기',
  'coh.cmd.alerts.all': '이 세션의 알림: 모두',
  'coh.cmd.alerts.waiting': '이 세션의 알림: 내 답 대기일 때만',
  'coh.cmd.alerts.off': '이 세션의 알림: 꺼짐',
  'coh.newtab.settingsWhere': '설정 > 프로바이더',
  'coh.schedule.add': '새 예약',
  'lead.note.session_empty_closed': '리더가 빈 세션 {name}을(를) 닫았습니다',
  'lead.note.session_closed': '내가 {name}을(를) 닫았습니다',
  'lead.note.session_close_no': '{name} 닫기에 나중에라고 답했습니다',
  'sessionClose.title': '{label} 닫기',
  'sessionClose.yes': '닫기',
  'sessionClose.onCard': '결정 위젯의 카드에서 닫으세요',
  'lead.note.cap_yes': '실행 자리 수를 {name}(으)로 바꿨습니다',
  'lead.note.cap_no': '실행 자리 {name}개에 나중에라고 답했습니다',
  'lead.note.role_yes': '역할 {name}을(를) 추가했습니다',
  'lead.note.role_no': '역할 {name}에 나중에라고 답했습니다',
};

export const ja = {
  'coh.cmd.usagePage': '使用量ページを開く',
  'coh.cmd.teamPage': 'チームページを開く（この場の仕組み、チームメイト）',
  'coh.cmd.assistantsPage': 'アシスタントページを開く',
  'coh.cmd.keysSheet': 'すべてのキーボードショートカットを表示',
  'coh.cmd.decisions': '判断を開く',
  'coh.cmd.schedules': 'スケジュールを開く',
  'coh.cmd.scheduleNew': '新しいスケジュール…',
  'coh.cmd.context': 'コンテキストを開く',
  'coh.cmd.alerts.all': 'このセッションの通知：すべて',
  'coh.cmd.alerts.waiting': 'このセッションの通知：あなたの対応待ちのときだけ',
  'coh.cmd.alerts.off': 'このセッションの通知：オフ',
  'coh.newtab.settingsWhere': '設定 > プロバイダー',
  'coh.schedule.add': '新しいスケジュール',
  'lead.note.session_empty_closed': 'リーダーが空のセッション {name} を閉じました',
  'lead.note.session_closed': '{name} を閉じました',
  'lead.note.session_close_no': '{name} は今は閉じないことにしました',
  'sessionClose.title': '{label} を閉じる',
  'sessionClose.yes': '閉じる',
  'sessionClose.onCard': '判断にあるカードから閉じてください',
  'lead.note.cap_yes': '稼働中の席を {name} に変更しました',
  'lead.note.cap_no': '稼働中の席を {name} にするのは今は見送りました',
  'lead.note.role_yes': 'ロール {name} を追加しました',
  'lead.note.role_no': 'ロール {name} は今は追加しないことにしました',
};

export const zhHans = {
  'coh.cmd.usagePage': '打开用量页面',
  'coh.cmd.teamPage': '打开团队页面（此处的工作方式、队友）',
  'coh.cmd.assistantsPage': '打开助理页面',
  'coh.cmd.keysSheet': '显示所有键盘快捷键',
  'coh.cmd.decisions': '打开决策',
  'coh.cmd.schedules': '打开定时任务',
  'coh.cmd.scheduleNew': '新建定时任务…',
  'coh.cmd.context': '打开上下文',
  'coh.cmd.alerts.all': '此会话的提醒：全部',
  'coh.cmd.alerts.waiting': '此会话的提醒：仅在等你时',
  'coh.cmd.alerts.off': '此会话的提醒：关闭',
  'coh.newtab.settingsWhere': '设置 > 提供方',
  'coh.schedule.add': '新建定时任务',
  'lead.note.session_empty_closed': '负责人关闭了空会话 {name}',
  'lead.note.session_closed': '你关闭了 {name}',
  'lead.note.session_close_no': '你暂缓了关闭 {name}',
  'sessionClose.title': '关闭 {label}',
  'sessionClose.yes': '关闭',
  'sessionClose.onCard': '在“决策”中通过它的卡片关闭',
  'lead.note.cap_yes': '你把运行中的岗位数改为 {name}',
  'lead.note.cap_no': '你暂缓了把运行中的岗位数改为 {name}',
  'lead.note.role_yes': '你添加了角色 {name}',
  'lead.note.role_no': '你暂缓了添加角色 {name}',
};

export const zhHant = {
  'coh.cmd.usagePage': '開啟用量頁面',
  'coh.cmd.teamPage': '開啟團隊頁面（此處如何運作、隊友）',
  'coh.cmd.assistantsPage': '開啟助理頁面',
  'coh.cmd.keysSheet': '顯示所有鍵盤快速鍵',
  'coh.cmd.decisions': '開啟決策',
  'coh.cmd.schedules': '開啟排程',
  'coh.cmd.scheduleNew': '新增排程…',
  'coh.cmd.context': '開啟上下文',
  'coh.cmd.alerts.all': '此工作階段的通知：全部',
  'coh.cmd.alerts.waiting': '此工作階段的通知：僅在等你處理時',
  'coh.cmd.alerts.off': '此工作階段的通知：關閉',
  'coh.newtab.settingsWhere': '設定 > 提供者',
  'coh.schedule.add': '新增排程',
  'lead.note.session_empty_closed': '負責人關閉了空白工作階段 {name}',
  'lead.note.session_closed': '你關閉了 {name}',
  'lead.note.session_close_no': '你暫不關閉 {name}',
  'sessionClose.title': '關閉 {label}',
  'sessionClose.yes': '關閉',
  'sessionClose.onCard': '從「決策」中它的卡片關閉',
  'lead.note.cap_yes': '你把同時執行的職位數改為 {name}',
  'lead.note.cap_no': '你暫不採用 {name} 個同時執行的職位',
  'lead.note.role_yes': '你新增了角色 {name}',
  'lead.note.role_no': '你暫不新增角色 {name}',
};

export const es = {
  'coh.cmd.usagePage': 'Abrir la página Uso',
  'coh.cmd.teamPage': 'Abrir la página Equipo (cómo funciona este lugar, compañeros)',
  'coh.cmd.assistantsPage': 'Abrir la página Asistentes',
  'coh.cmd.keysSheet': 'Mostrar todos los atajos de teclado',
  'coh.cmd.decisions': 'Abrir Decisiones',
  'coh.cmd.schedules': 'Abrir Programaciones',
  'coh.cmd.scheduleNew': 'Nueva programación…',
  'coh.cmd.context': 'Abrir Contexto',
  'coh.cmd.alerts.all': 'Alertas de esta sesión: todas',
  'coh.cmd.alerts.waiting': 'Alertas de esta sesión: solo cuando te espera',
  'coh.cmd.alerts.off': 'Alertas de esta sesión: desactivadas',
  'coh.newtab.settingsWhere': 'Ajustes > Proveedores',
  'coh.schedule.add': 'Nueva programación',
  'lead.note.session_empty_closed': 'El líder cerró la sesión vacía {name}',
  'lead.note.session_closed': 'Cerraste {name}',
  'lead.note.session_close_no': 'Pospusiste cerrar {name}',
  'sessionClose.title': 'Cerrar {label}',
  'sessionClose.yes': 'Cerrar',
  'sessionClose.onCard': 'Ciérrala desde su tarjeta en Decisiones',
  'lead.note.cap_yes': 'Cambiaste los puestos activos a {name}',
  'lead.note.cap_no': 'Pospusiste cambiar los puestos activos a {name}',
  'lead.note.role_yes': 'Añadiste el rol {name}',
  'lead.note.role_no': 'Pospusiste el rol {name}',
};

export const fr = {
  'coh.cmd.usagePage': 'Ouvrir la page Utilisation',
  'coh.cmd.teamPage': 'Ouvrir la page Équipe (comment ce lieu fonctionne, coéquipiers)',
  'coh.cmd.assistantsPage': 'Ouvrir la page Assistants',
  'coh.cmd.keysSheet': 'Afficher tous les raccourcis clavier',
  'coh.cmd.decisions': 'Ouvrir Décisions',
  'coh.cmd.schedules': 'Ouvrir Planifications',
  'coh.cmd.scheduleNew': 'Nouvelle planification…',
  'coh.cmd.context': 'Ouvrir Contexte',
  'coh.cmd.alerts.all': 'Alertes pour cette session : toutes',
  'coh.cmd.alerts.waiting': 'Alertes pour cette session : seulement quand elle vous attend',
  'coh.cmd.alerts.off': 'Alertes pour cette session : désactivées',
  'coh.newtab.settingsWhere': 'Réglages > Fournisseurs',
  'coh.schedule.add': 'Nouvelle planification',
  'lead.note.session_empty_closed': 'Le responsable a fermé la session vide {name}',
  'lead.note.session_closed': 'Vous avez fermé {name}',
  'lead.note.session_close_no': 'Vous avez reporté la fermeture de {name}',
  'sessionClose.title': 'Fermer {label}',
  'sessionClose.yes': 'Fermer',
  'sessionClose.onCard': 'Fermez-la depuis sa carte dans Décisions',
  'lead.note.cap_yes': 'Vous avez réglé les postes actifs sur {name}',
  'lead.note.cap_no': 'Vous avez reporté le passage à {name} postes actifs',
  'lead.note.role_yes': 'Vous avez ajouté le rôle {name}',
  'lead.note.role_no': 'Vous avez reporté le rôle {name}',
};

export const pt = {
  'coh.cmd.usagePage': 'Abrir a página Uso',
  'coh.cmd.teamPage': 'Abrir a página Equipe (como este lugar funciona, colegas)',
  'coh.cmd.assistantsPage': 'Abrir a página Assistentes',
  'coh.cmd.keysSheet': 'Mostrar todos os atalhos de teclado',
  'coh.cmd.decisions': 'Abrir Decisões',
  'coh.cmd.schedules': 'Abrir Agendamentos',
  'coh.cmd.scheduleNew': 'Novo agendamento…',
  'coh.cmd.context': 'Abrir Contexto',
  'coh.cmd.alerts.all': 'Alertas desta sessão: todos',
  'coh.cmd.alerts.waiting': 'Alertas desta sessão: só quando ela espera por você',
  'coh.cmd.alerts.off': 'Alertas desta sessão: desligados',
  'coh.newtab.settingsWhere': 'Configurações > Provedores',
  'coh.schedule.add': 'Novo agendamento',
  'lead.note.session_empty_closed': 'O líder fechou a sessão vazia {name}',
  'lead.note.session_closed': 'Você fechou {name}',
  'lead.note.session_close_no': 'Você respondeu “Agora não” para fechar {name}',
  'sessionClose.title': 'Fechar {label}',
  'sessionClose.yes': 'Fechar',
  'sessionClose.onCard': 'Feche pelo cartão em Decisões',
  'lead.note.cap_yes': 'Você mudou os postos ativos para {name}',
  'lead.note.cap_no': 'Você respondeu “Agora não” a {name} postos ativos',
  'lead.note.role_yes': 'Você adicionou o papel {name}',
  'lead.note.role_no': 'Você respondeu “Agora não” ao papel {name}',
};
