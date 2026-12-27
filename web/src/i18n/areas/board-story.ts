// The Board card's detail as the locked mockup draws it: now, steps, goal, result, next, notes, and the Terminal tab.
declare module '../index' {
  interface AreaKeys {
    'board.story.now': true;
    'board.story.steps': true;
    'board.story.goal': true;
    'board.story.noGoal': true;
    'board.story.next': true;
    'board.story.notes': true;
    'board.story.wrote': true;
    'board.story.asked': true;
    'board.story.last': true;
    'board.story.core': true;
    'board.story.answer': true;
    'board.story.claimed': true;
    'board.story.done': true;
    'board.story.failed': true;
    'board.story.blocked': true;
    'board.story.passed': true;
    'board.story.changes': true;
    'board.story.step.done': true;
    'board.story.step.now': true;
    'board.story.step.none': true;
    'board.story.viewTask': true;
    'board.story.session': true;
    'board.story.reviewer': true;
    'board.story.task': true;
    'board.story.event': true;
    'board.detail.tab.terminal': true;
  }
}

export const en = {
  'board.story.now': 'Now',
  'board.story.steps': 'Steps',
  'board.story.goal': 'Goal',
  'board.story.noGoal': 'No goal written yet',
  'board.story.next': 'Next',
  'board.story.notes': 'Notes',
  'board.story.wrote': 'Written by {who}',
  'board.story.asked': '{who} asks',
  'board.story.last': 'Last message · {who}',
  'board.story.core': 'Checked by Nunchiro',
  'board.story.answer': 'Answer in Decisions',
  'board.story.claimed': 'Result · claimed',
  'board.story.done': 'Reported as done',
  'board.story.failed': 'Reported as failed',
  'board.story.blocked': 'Reported as blocked',
  'board.story.passed': 'Review passed',
  'board.story.changes': 'Changes requested',
  'board.story.step.done': 'done',
  'board.story.step.now': 'now',
  'board.story.step.none': 'nothing recorded',
  'board.story.viewTask': 'View the task it waits for',
  'board.story.session': 'Session number',
  'board.story.reviewer': 'Reviewer',
  'board.story.task': 'Another task',
  'board.story.event': 'Something outside',
  'board.detail.tab.terminal': 'Terminal',
};

export const ko = {
  'board.story.now': '지금',
  'board.story.steps': '단계',
  'board.story.goal': '목표',
  'board.story.noGoal': '아직 적힌 목표가 없습니다',
  'board.story.next': '다음 할 일',
  'board.story.notes': '메모',
  'board.story.wrote': '{who} 작성',
  'board.story.asked': '{who}의 질문',
  'board.story.last': '마지막 메시지 · {who}',
  'board.story.core': 'Nunchiro가 확인함',
  'board.story.answer': '결정에서 답하기',
  'board.story.claimed': '결과 · 작업자 주장',
  'board.story.done': '완료로 보고함',
  'board.story.failed': '실패로 보고함',
  'board.story.blocked': '막힘으로 보고함',
  'board.story.passed': '검토 통과',
  'board.story.changes': '수정 요청됨',
  'board.story.step.done': '완료',
  'board.story.step.now': '지금',
  'board.story.step.none': '기록 없음',
  'board.story.viewTask': '기다리는 작업 보기',
  'board.story.session': '세션 번호',
  'board.story.reviewer': '검토자',
  'board.story.task': '다른 작업',
  'board.story.event': '외부 일',
  'board.detail.tab.terminal': '터미널',
};

export const ja = {
  'board.story.now': '現在',
  'board.story.steps': 'ステップ',
  'board.story.goal': '目標',
  'board.story.noGoal': '目標はまだ書かれていません',
  'board.story.next': '次にすること',
  'board.story.notes': 'メモ',
  'board.story.wrote': '{who} が記入',
  'board.story.asked': '{who} の質問',
  'board.story.last': '最後のメッセージ · {who}',
  'board.story.core': 'Nunchiro が確認',
  'board.story.answer': '判断で回答',
  'board.story.claimed': '結果 · 自己申告',
  'board.story.done': '完了と報告',
  'board.story.failed': '失敗と報告',
  'board.story.blocked': 'ブロック中と報告',
  'board.story.passed': 'レビュー通過',
  'board.story.changes': '変更の依頼あり',
  'board.story.step.done': '完了',
  'board.story.step.now': '現在',
  'board.story.step.none': '記録なし',
  'board.story.viewTask': '待っているタスクを表示',
  'board.story.session': 'セッション番号',
  'board.story.reviewer': 'レビュアー',
  'board.story.task': '別のタスク',
  'board.story.event': '外部の出来事',
  'board.detail.tab.terminal': 'ターミナル',
};

export const zhHans = {
  'board.story.now': '现在',
  'board.story.steps': '步骤',
  'board.story.goal': '目标',
  'board.story.noGoal': '尚未填写目标',
  'board.story.next': '下一步',
  'board.story.notes': '备注',
  'board.story.wrote': '由 {who} 填写',
  'board.story.asked': '{who} 提问',
  'board.story.last': '最后一条消息 · {who}',
  'board.story.core': '由 Nunchiro 确认',
  'board.story.answer': '在决策中回答',
  'board.story.claimed': '结果 · 自报',
  'board.story.done': '报告为完成',
  'board.story.failed': '报告为失败',
  'board.story.blocked': '报告为受阻',
  'board.story.passed': '审核通过',
  'board.story.changes': '要求修改',
  'board.story.step.done': '完成',
  'board.story.step.now': '现在',
  'board.story.step.none': '无记录',
  'board.story.viewTask': '查看所等待的任务',
  'board.story.session': '会话编号',
  'board.story.reviewer': '审核者',
  'board.story.task': '另一个任务',
  'board.story.event': '外部事件',
  'board.detail.tab.terminal': '终端',
};

export const zhHant = {
  'board.story.now': '現在',
  'board.story.steps': '步驟',
  'board.story.goal': '目標',
  'board.story.noGoal': '尚未填寫目標',
  'board.story.next': '下一步',
  'board.story.notes': '備註',
  'board.story.wrote': '由 {who} 填寫',
  'board.story.asked': '{who} 提問',
  'board.story.last': '最後一則訊息 · {who}',
  'board.story.core': '由 Nunchiro 確認',
  'board.story.answer': '在決策中回答',
  'board.story.claimed': '結果 · 自報',
  'board.story.done': '回報為完成',
  'board.story.failed': '回報為失敗',
  'board.story.blocked': '回報為受阻',
  'board.story.passed': '審查通過',
  'board.story.changes': '要求修改',
  'board.story.step.done': '完成',
  'board.story.step.now': '現在',
  'board.story.step.none': '無記錄',
  'board.story.viewTask': '檢視所等待的任務',
  'board.story.session': '工作階段編號',
  'board.story.reviewer': '審查者',
  'board.story.task': '另一個任務',
  'board.story.event': '外部事件',
  'board.detail.tab.terminal': '終端機',
};

export const es = {
  'board.story.now': 'Ahora',
  'board.story.steps': 'Pasos',
  'board.story.goal': 'Objetivo',
  'board.story.noGoal': 'Aún no hay objetivo escrito',
  'board.story.next': 'Siguiente',
  'board.story.notes': 'Notas',
  'board.story.wrote': 'Escrito por {who}',
  'board.story.asked': 'Pregunta de {who}',
  'board.story.last': 'Último mensaje · {who}',
  'board.story.core': 'Comprobado por Nunchiro',
  'board.story.answer': 'Responder en Decisiones',
  'board.story.claimed': 'Resultado · declarado',
  'board.story.done': 'Informado como hecho',
  'board.story.failed': 'Informado como fallido',
  'board.story.blocked': 'Informado como bloqueado',
  'board.story.passed': 'Revisión superada',
  'board.story.changes': 'Cambios solicitados',
  'board.story.step.done': 'hecho',
  'board.story.step.now': 'ahora',
  'board.story.step.none': 'sin registro',
  'board.story.viewTask': 'Ver la tarea que espera',
  'board.story.session': 'Número de sesión',
  'board.story.reviewer': 'Revisor',
  'board.story.task': 'Otra tarea',
  'board.story.event': 'Algo externo',
  'board.detail.tab.terminal': 'Terminal',
};

export const fr = {
  'board.story.now': 'Maintenant',
  'board.story.steps': 'Étapes',
  'board.story.goal': 'Objectif',
  'board.story.noGoal': 'Aucun objectif écrit',
  'board.story.next': 'Suite',
  'board.story.notes': 'Notes',
  'board.story.wrote': 'Écrit par {who}',
  'board.story.asked': 'Question de {who}',
  'board.story.last': 'Dernier message · {who}',
  'board.story.core': 'Vérifié par Nunchiro',
  'board.story.answer': 'Répondre dans Décisions',
  'board.story.claimed': 'Résultat · déclaré',
  'board.story.done': 'Déclaré terminé',
  'board.story.failed': 'Déclaré en échec',
  'board.story.blocked': 'Déclaré bloqué',
  'board.story.passed': 'Revue réussie',
  'board.story.changes': 'Modifications demandées',
  'board.story.step.done': 'terminé',
  'board.story.step.now': 'maintenant',
  'board.story.step.none': 'rien d’enregistré',
  'board.story.viewTask': 'Voir la tâche attendue',
  'board.story.session': 'Numéro de session',
  'board.story.reviewer': 'Relecteur',
  'board.story.task': 'Une autre tâche',
  'board.story.event': 'Un événement externe',
  'board.detail.tab.terminal': 'Terminal',
};

export const pt = {
  'board.story.now': 'Agora',
  'board.story.steps': 'Etapas',
  'board.story.goal': 'Objetivo',
  'board.story.noGoal': 'Nenhum objetivo escrito ainda',
  'board.story.next': 'Próximo',
  'board.story.notes': 'Notas',
  'board.story.wrote': 'Escrito por {who}',
  'board.story.asked': 'Pergunta de {who}',
  'board.story.last': 'Última mensagem · {who}',
  'board.story.core': 'Verificado pelo Nunchiro',
  'board.story.answer': 'Responder em Decisões',
  'board.story.claimed': 'Resultado · declarado',
  'board.story.done': 'Informado como concluído',
  'board.story.failed': 'Informado como falho',
  'board.story.blocked': 'Informado como bloqueado',
  'board.story.passed': 'Revisão aprovada',
  'board.story.changes': 'Alterações solicitadas',
  'board.story.step.done': 'concluído',
  'board.story.step.now': 'agora',
  'board.story.step.none': 'nada registrado',
  'board.story.viewTask': 'Ver a tarefa que ela espera',
  'board.story.session': 'Número da sessão',
  'board.story.reviewer': 'Revisor',
  'board.story.task': 'Outra tarefa',
  'board.story.event': 'Algo externo',
  'board.detail.tab.terminal': 'Terminal',
};
