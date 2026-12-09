// ORCH-2 O2-07: Work Item (`Source::Item`) board card chips, Waiting column state, and Details/History panel rows.
declare module '../index' {
  interface AreaKeys {
    "board.state.waiting": true;
    "board.item.waitingChip": true;
    "board.item.prChip": true;
    "board.item.workers": true;
    "board.item.receiptChip": true;
    "board.item.row.links": true;
    "board.item.row.custody": true;
    "board.item.row.nextActor": true;
    "board.item.row.pinned": true;
    "board.item.row.openWork": true;
    "board.item.custody.agent": true;
    "board.item.custody.owner": true;
    "board.item.actor.owner": true;
    "board.item.actor.external": true;
    "board.item.actor.writer": true;
    "board.item.actor.coordinator": true;
    "board.item.actor.none": true;
    "board.item.status.needs_you": true;
    "board.item.status.waiting": true;
    "board.item.status.working": true;
    "board.item.status.review": true;
    "board.item.status.planned": true;
    "board.item.status.done": true;
    "board.item.status.dropped": true;
    "board.item.pinnedOver": true;
    "board.item.closedUndo": true;
    "board.item.word": true;
    "board.item.noLinks": true;
  }
}

export const en = {
  "board.state.waiting": "waiting",
  "board.item.waitingChip": "waiting · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} workers",
  "board.item.receiptChip": "receipt",
  "board.item.row.links": "Links",
  "board.item.row.custody": "Custody",
  "board.item.row.nextActor": "Next actor",
  "board.item.row.pinned": "Pinned",
  "board.item.row.openWork": "Open work",
  "board.item.custody.agent": "Agent",
  "board.item.custody.owner": "Owner",
  "board.item.actor.owner": "Owner",
  "board.item.actor.external": "External",
  "board.item.actor.writer": "Writer",
  "board.item.actor.coordinator": "Coordinator",
  "board.item.actor.none": "None",
  "board.item.status.needs_you": "Needs decision",
  "board.item.status.waiting": "Waiting",
  "board.item.status.working": "Working",
  "board.item.status.review": "Review",
  "board.item.status.planned": "Planned",
  "board.item.status.done": "Done",
  "board.item.status.dropped": "Dropped",
  "board.item.pinnedOver": "{column} (over {status})",
  "board.item.closedUndo": "Closed {title}",
  "board.item.word": "item",
  "board.item.noLinks": "None",
};

export const ko = {
  "board.state.waiting": "대기",
  "board.item.waitingChip": "대기 · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "작업자 {n}명",
  "board.item.receiptChip": "영수증",
  "board.item.row.links": "링크",
  "board.item.row.custody": "보관 주체",
  "board.item.row.nextActor": "다음 담당",
  "board.item.row.pinned": "고정됨",
  "board.item.row.openWork": "남은 작업",
  "board.item.custody.agent": "에이전트",
  "board.item.custody.owner": "소유자",
  "board.item.actor.owner": "소유자",
  "board.item.actor.external": "외부 대기",
  "board.item.actor.writer": "작성자",
  "board.item.actor.coordinator": "조정자",
  "board.item.actor.none": "없음",
  "board.item.status.needs_you": "결정 필요",
  "board.item.status.waiting": "대기 중",
  "board.item.status.working": "작업 중",
  "board.item.status.review": "검토",
  "board.item.status.planned": "예정",
  "board.item.status.done": "완료",
  "board.item.status.dropped": "중단됨",
  "board.item.pinnedOver": "{column} ({status} 위 고정)",
  "board.item.closedUndo": "{title} 닫힘",
  "board.item.word": "항목",
  "board.item.noLinks": "없음",
};

export const ja = {
  "board.state.waiting": "待機中",
  "board.item.waitingChip": "待機 · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "ワーカー {n} 人",
  "board.item.receiptChip": "証跡",
  "board.item.row.links": "リンク",
  "board.item.row.custody": "管理主体",
  "board.item.row.nextActor": "次の担当",
  "board.item.row.pinned": "固定",
  "board.item.row.openWork": "未完了作業",
  "board.item.custody.agent": "エージェント",
  "board.item.custody.owner": "オーナー",
  "board.item.actor.owner": "オーナー",
  "board.item.actor.external": "外部待ち",
  "board.item.actor.writer": "ライター",
  "board.item.actor.coordinator": "コーディネーター",
  "board.item.actor.none": "なし",
  "board.item.status.needs_you": "要判断",
  "board.item.status.waiting": "待機中",
  "board.item.status.working": "作業中",
  "board.item.status.review": "レビュー",
  "board.item.status.planned": "予定",
  "board.item.status.done": "完了",
  "board.item.status.dropped": "中止",
  "board.item.pinnedOver": "{column}（{status} を上書き）",
  "board.item.closedUndo": "{title} を完了しました",
  "board.item.word": "項目",
  "board.item.noLinks": "なし",
};

export const zhHans = {
  "board.state.waiting": "等待中",
  "board.item.waitingChip": "等待 · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} 个工作进程",
  "board.item.receiptChip": "凭证",
  "board.item.row.links": "链接",
  "board.item.row.custody": "托管方",
  "board.item.row.nextActor": "下一步",
  "board.item.row.pinned": "已固定",
  "board.item.row.openWork": "未完成项",
  "board.item.custody.agent": "代理",
  "board.item.custody.owner": "所有者",
  "board.item.actor.owner": "所有者",
  "board.item.actor.external": "外部",
  "board.item.actor.writer": "写入者",
  "board.item.actor.coordinator": "协调者",
  "board.item.actor.none": "无",
  "board.item.status.needs_you": "需要决策",
  "board.item.status.waiting": "等待中",
  "board.item.status.working": "工作中",
  "board.item.status.review": "审查",
  "board.item.status.planned": "计划中",
  "board.item.status.done": "完成",
  "board.item.status.dropped": "已放弃",
  "board.item.pinnedOver": "{column}（覆盖 {status}）",
  "board.item.closedUndo": "已关闭 {title}",
  "board.item.word": "工作项",
  "board.item.noLinks": "无",
};

export const zhHant = {
  "board.state.waiting": "等待中",
  "board.item.waitingChip": "等待 · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} 個工作程序",
  "board.item.receiptChip": "佐證",
  "board.item.row.links": "連結",
  "board.item.row.custody": "託管方",
  "board.item.row.nextActor": "下一步",
  "board.item.row.pinned": "已固定",
  "board.item.row.openWork": "未完成項",
  "board.item.custody.agent": "代理",
  "board.item.custody.owner": "擁有者",
  "board.item.actor.owner": "擁有者",
  "board.item.actor.external": "外部",
  "board.item.actor.writer": "寫入者",
  "board.item.actor.coordinator": "協調者",
  "board.item.actor.none": "無",
  "board.item.status.needs_you": "需要決策",
  "board.item.status.waiting": "等待中",
  "board.item.status.working": "工作中",
  "board.item.status.review": "審查",
  "board.item.status.planned": "計畫中",
  "board.item.status.done": "完成",
  "board.item.status.dropped": "已放棄",
  "board.item.pinnedOver": "{column}（覆蓋 {status}）",
  "board.item.closedUndo": "已關閉 {title}",
  "board.item.word": "工作項",
  "board.item.noLinks": "無",
};

export const es = {
  "board.state.waiting": "esperando",
  "board.item.waitingChip": "esperando · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} trabajadores",
  "board.item.receiptChip": "comprobante",
  "board.item.row.links": "Enlaces",
  "board.item.row.custody": "Custodia",
  "board.item.row.nextActor": "Siguiente",
  "board.item.row.pinned": "Fijado",
  "board.item.row.openWork": "Trabajo abierto",
  "board.item.custody.agent": "Agente",
  "board.item.custody.owner": "Propietario",
  "board.item.actor.owner": "Propietario",
  "board.item.actor.external": "Externo",
  "board.item.actor.writer": "Escritor",
  "board.item.actor.coordinator": "Coordinador",
  "board.item.actor.none": "Ninguno",
  "board.item.status.needs_you": "Necesita decisión",
  "board.item.status.waiting": "Esperando",
  "board.item.status.working": "Trabajando",
  "board.item.status.review": "Revisión",
  "board.item.status.planned": "Planificado",
  "board.item.status.done": "Hecho",
  "board.item.status.dropped": "Descartado",
  "board.item.pinnedOver": "{column} (sobre {status})",
  "board.item.closedUndo": "Cerrado {title}",
  "board.item.word": "elemento",
  "board.item.noLinks": "Ninguno",
};

export const fr = {
  "board.state.waiting": "en attente",
  "board.item.waitingChip": "en attente · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} agents",
  "board.item.receiptChip": "justificatif",
  "board.item.row.links": "Liens",
  "board.item.row.custody": "Garde",
  "board.item.row.nextActor": "Prochain acteur",
  "board.item.row.pinned": "Épinglé",
  "board.item.row.openWork": "Travail en cours",
  "board.item.custody.agent": "Agent",
  "board.item.custody.owner": "Propriétaire",
  "board.item.actor.owner": "Propriétaire",
  "board.item.actor.external": "Externe",
  "board.item.actor.writer": "Rédacteur",
  "board.item.actor.coordinator": "Coordinateur",
  "board.item.actor.none": "Aucun",
  "board.item.status.needs_you": "Décision requise",
  "board.item.status.waiting": "En attente",
  "board.item.status.working": "En cours",
  "board.item.status.review": "À relire",
  "board.item.status.planned": "Planifié",
  "board.item.status.done": "Fait",
  "board.item.status.dropped": "Abandonné",
  "board.item.pinnedOver": "{column} (sur {status})",
  "board.item.closedUndo": "Fermé {title}",
  "board.item.word": "élément",
  "board.item.noLinks": "Aucun",
};

export const pt = {
  "board.state.waiting": "aguardando",
  "board.item.waitingChip": "aguardando · {note}",
  "board.item.prChip": "PR #{n}",
  "board.item.workers": "{n} trabalhadores",
  "board.item.receiptChip": "comprovante",
  "board.item.row.links": "Links",
  "board.item.row.custody": "Custódia",
  "board.item.row.nextActor": "Próximo ator",
  "board.item.row.pinned": "Fixado",
  "board.item.row.openWork": "Trabalho aberto",
  "board.item.custody.agent": "Agente",
  "board.item.custody.owner": "Proprietário",
  "board.item.actor.owner": "Proprietário",
  "board.item.actor.external": "Externo",
  "board.item.actor.writer": "Escritor",
  "board.item.actor.coordinator": "Coordenador",
  "board.item.actor.none": "Nenhum",
  "board.item.status.needs_you": "Precisa de decisão",
  "board.item.status.waiting": "Aguardando",
  "board.item.status.working": "Trabalhando",
  "board.item.status.review": "Revisão",
  "board.item.status.planned": "Planejado",
  "board.item.status.done": "Feito",
  "board.item.status.dropped": "Descartado",
  "board.item.pinnedOver": "{column} (sobre {status})",
  "board.item.closedUndo": "Fechado {title}",
  "board.item.word": "item",
  "board.item.noLinks": "Nenhum",
};
