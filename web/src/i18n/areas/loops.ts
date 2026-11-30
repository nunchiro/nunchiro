// Ticket 1003: open loops, the user's promises and what the user waits for, kept by the core (loops.rs). The cards in
// Decisions and their one-line form in the Home view's "Needs you". English only for now (the other languages fall back
// to it until their native read).
declare module '../index' {
  interface AreaKeys {
    'loops.title.add': true;
    'loops.title.close': true;
    'loops.title.overdue': true;
    'loops.words.promise': true;
    'loops.words.waiting': true;
    'loops.line': true;
    'loops.card.heard': true;
    'loops.card.done': true;
    'loops.card.due': true;
    'loops.card.source': true;
    'loops.act.keep': true;
    'loops.act.close': true;
    'loops.act.done': true;
    'loops.act.open': true;
    'loops.quiet.add': true;
    'loops.quiet.close': true;
    'loops.quiet.overdue': true;
    'loops.onCard': true;
    'lead.note.loop_yes': true;
    'lead.note.loop_no': true;
    'lead.note.loop_closed': true;
  }
}

export const en = {
  'loops.title.add': 'Keep track?',
  'loops.title.close': 'Done?',
  'loops.title.overdue': 'Overdue',
  'loops.words.promise': 'You promised {who}: {what}',
  'loops.words.waiting': 'Waiting for {who}: {what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} heard: {words}',
  'loops.card.done': '{from} says it is done: {why}',
  'loops.card.due': 'Due {date}',
  'loops.card.source': 'from {source}',
  'loops.act.keep': 'Keep track',
  'loops.act.close': 'Close it',
  'loops.act.done': 'Done, close it',
  'loops.act.open': 'Still open',
  'loops.quiet.add': 'Nothing is kept before your yes',
  'loops.quiet.close': 'It stays open until your yes',
  'loops.quiet.overdue': 'Still open keeps it counted as overdue and does not ask again',
  'loops.onCard': 'Answer it on its card in Decisions',
  'lead.note.loop_yes': 'You kept track of the open loop with {name}',
  'lead.note.loop_no': 'You said no to the open-loop card about {name}',
  'lead.note.loop_closed': 'You closed the open loop with {name}',
};

export const ko = {
  'loops.title.add': '챙기시겠습니까?',
  'loops.title.close': '끝났습니까?',
  'loops.title.overdue': '기한 지남',
  'loops.words.promise': '{who}에게 약속함: {what}',
  'loops.words.waiting': '{who}을(를) 기다리는 중: {what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from}이(가) 들은 내용: {words}',
  'loops.card.done': '{from}이(가) 끝났다고 함: {why}',
  'loops.card.due': '기한 {date}',
  'loops.card.source': '출처 {source}',
  'loops.act.keep': '챙기기',
  'loops.act.close': '닫기',
  'loops.act.done': '끝남, 닫기',
  'loops.act.open': '아직 진행 중',
  'loops.quiet.add': '내가 예라고 하기 전에는 아무것도 남기지 않습니다',
  'loops.quiet.close': '내가 예라고 할 때까지 열려 있습니다',
  'loops.quiet.overdue': '아직 진행 중을 고르면 기한 지남으로 계속 세고 다시 묻지 않습니다',
  'loops.onCard': '결정 목록의 카드에서 답하세요',
  'lead.note.loop_yes': '{name}와(과)의 미결 항목을 챙겼습니다',
  'lead.note.loop_no': '{name}에 관한 미결 항목 카드에 아니요라고 답했습니다',
  'lead.note.loop_closed': '{name}와(과)의 미결 항목을 닫았습니다',
};

export const ja = {
  'loops.title.add': '追跡しますか？',
  'loops.title.close': '完了しましたか？',
  'loops.title.overdue': '期限切れ',
  'loops.words.promise': '{who} への約束：{what}',
  'loops.words.waiting': '{who} を待っています：{what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} が聞いた内容：{words}',
  'loops.card.done': '{from} は完了したと言っています：{why}',
  'loops.card.due': '期限 {date}',
  'loops.card.source': '出どころ：{source}',
  'loops.act.keep': '追跡',
  'loops.act.close': '閉じる',
  'loops.act.done': '完了、閉じる',
  'loops.act.open': 'まだ未完了',
  'loops.quiet.add': 'あなたが承認するまで何も記録されません',
  'loops.quiet.close': 'あなたが承認するまで未完了のままです',
  'loops.quiet.overdue': '「まだ未完了」にすると期限切れとして数えられたままになり、再び確認されません',
  'loops.onCard': '判断にあるカードで回答してください',
  'lead.note.loop_yes': '{name} との未完了事項を追跡しました',
  'lead.note.loop_no': '{name} についての未完了事項カードを却下しました',
  'lead.note.loop_closed': '{name} との未完了事項を閉じました',
};

export const zhHans = {
  'loops.title.add': '要跟进吗？',
  'loops.title.close': '完成了吗？',
  'loops.title.overdue': '已逾期',
  'loops.words.promise': '你答应了 {who}：{what}',
  'loops.words.waiting': '等待 {who}：{what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} 听到：{words}',
  'loops.card.done': '{from} 说已完成：{why}',
  'loops.card.due': '截止 {date}',
  'loops.card.source': '来自 {source}',
  'loops.act.keep': '跟进',
  'loops.act.close': '关闭它',
  'loops.act.done': '已完成，关闭',
  'loops.act.open': '仍未完成',
  'loops.quiet.add': '在你同意之前不会记录任何内容',
  'loops.quiet.close': '在你同意之前它保持未完成',
  'loops.quiet.overdue': '选择“仍未完成”会继续算作逾期，且不会再问',
  'loops.onCard': '请在决策中它的卡片上回答',
  'lead.note.loop_yes': '你开始跟进与 {name} 的未结事项',
  'lead.note.loop_no': '你拒绝了关于 {name} 的未结事项卡片',
  'lead.note.loop_closed': '你关闭了与 {name} 的未结事项',
};

export const zhHant = {
  'loops.title.add': '要追蹤嗎？',
  'loops.title.close': '完成了嗎？',
  'loops.title.overdue': '已逾期',
  'loops.words.promise': '你答應 {who}：{what}',
  'loops.words.waiting': '等待 {who}：{what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} 聽到：{words}',
  'loops.card.done': '{from} 表示已完成：{why}',
  'loops.card.due': '{date} 到期',
  'loops.card.source': '來自 {source}',
  'loops.act.keep': '追蹤',
  'loops.act.close': '結案',
  'loops.act.done': '已完成，結案',
  'loops.act.open': '仍未完成',
  'loops.quiet.add': '你同意之前不會保留任何東西',
  'loops.quiet.close': '你同意之前會保持未結',
  'loops.quiet.overdue': '選「仍未完成」會繼續算作逾期，且不會再詢問',
  'loops.onCard': '請在「決策」中的卡片上回答',
  'lead.note.loop_yes': '你追蹤了與 {name} 的未結事項',
  'lead.note.loop_no': '你拒絕了關於 {name} 的未結事項卡片',
  'lead.note.loop_closed': '你結案了與 {name} 的未結事項',
};

export const es = {
  'loops.title.add': '¿Hacer seguimiento?',
  'loops.title.close': '¿Hecho?',
  'loops.title.overdue': 'Vencido',
  'loops.words.promise': 'Prometiste a {who}: {what}',
  'loops.words.waiting': 'Esperando a {who}: {what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} oyó: {words}',
  'loops.card.done': '{from} dice que está hecho: {why}',
  'loops.card.due': 'Vence el {date}',
  'loops.card.source': 'de {source}',
  'loops.act.keep': 'Hacer seguimiento',
  'loops.act.close': 'Cerrarlo',
  'loops.act.done': 'Hecho, cerrarlo',
  'loops.act.open': 'Sigue abierto',
  'loops.quiet.add': 'No se guarda nada hasta que digas que sí',
  'loops.quiet.close': 'Sigue abierto hasta que digas que sí',
  'loops.quiet.overdue': 'Sigue abierto lo mantiene contado como vencido y no vuelve a preguntar',
  'loops.onCard': 'Respóndela en su tarjeta en Decisiones',
  'lead.note.loop_yes': 'Hiciste seguimiento del asunto pendiente con {name}',
  'lead.note.loop_no': 'Dijiste que no a la tarjeta del asunto pendiente sobre {name}',
  'lead.note.loop_closed': 'Cerraste el asunto pendiente con {name}',
};

export const fr = {
  'loops.title.add': 'Suivre ?',
  'loops.title.close': 'Terminé ?',
  'loops.title.overdue': 'En retard',
  'loops.words.promise': 'Vous avez promis à {who} : {what}',
  'loops.words.waiting': 'En attente de {who} : {what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} a entendu : {words}',
  'loops.card.done': '{from} dit que c’est fait : {why}',
  'loops.card.due': 'Échéance le {date}',
  'loops.card.source': 'source : {source}',
  'loops.act.keep': 'Suivre',
  'loops.act.close': 'Clore',
  'loops.act.done': 'Fait, clore',
  'loops.act.open': 'Toujours ouvert',
  'loops.quiet.add': 'Rien n’est suivi avant votre oui',
  'loops.quiet.close': 'Reste ouvert jusqu’à votre oui',
  'loops.quiet.overdue': 'Toujours ouvert le garde compté en retard et ne redemande pas',
  'loops.onCard': 'Répondez sur sa carte dans Décisions',
  'lead.note.loop_yes': 'Vous suivez le point ouvert avec {name}',
  'lead.note.loop_no': 'Vous avez dit non à la carte de point ouvert concernant {name}',
  'lead.note.loop_closed': 'Vous avez clos le point ouvert avec {name}',
};

export const pt = {
  'loops.title.add': 'Acompanhar?',
  'loops.title.close': 'Concluído?',
  'loops.title.overdue': 'Atrasado',
  'loops.words.promise': 'Você prometeu a {who}: {what}',
  'loops.words.waiting': 'Esperando {who}: {what}',
  'loops.line': '{title} · {words}',
  'loops.card.heard': '{from} ouviu: {words}',
  'loops.card.done': '{from} diz que está concluído: {why}',
  'loops.card.due': 'Prazo: {date}',
  'loops.card.source': 'origem: {source}',
  'loops.act.keep': 'Acompanhar',
  'loops.act.close': 'Encerrar',
  'loops.act.done': 'Concluído, encerrar',
  'loops.act.open': 'Ainda aberto',
  'loops.quiet.add': 'Nada é guardado antes do seu sim',
  'loops.quiet.close': 'Fica aberto até o seu sim',
  'loops.quiet.overdue': 'Ainda aberto o mantém contado como atrasado e não pergunta de novo',
  'loops.onCard': 'Responda pelo cartão em Decisões',
  'lead.note.loop_yes': 'Você passou a acompanhar a pendência com {name}',
  'lead.note.loop_no': 'Você disse não ao cartão de pendência sobre {name}',
  'lead.note.loop_closed': 'Você encerrou a pendência com {name}',
};
