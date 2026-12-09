// Managed skill diff proposal & revert cards (web/src/decisions/SkillDiffCard.tsx) across all 8 shipped locales.
declare module '../index' {
  interface AreaKeys {
    'skillDiff.title': true;
    'skillDiff.revertTitle': true;
    'skillDiff.revertBanner': true;
    'skillDiff.outsideWarning': true;
    'skillDiff.item': true;
    'skillDiff.diffLabel': true;
    'skillDiff.approve': true;
    'skillDiff.revertApprove': true;
    'skillDiff.reject': true;
    'skillDiff.err.changed': true;
    'skillDiff.err.stagedChanged': true;
    'skillDiff.err.stagedMissing': true;
    'skillDiff.err.budget': true;
    'skillDiff.err.secret': true;
    'skillDiff.err.tooLarge': true;
    'skillDiff.err.encoding': true;
  }
}

export const en = {
  'skillDiff.title': 'Skill update · {name}',
  'skillDiff.revertTitle': 'Revert skill · {name}',
  'skillDiff.revertBanner': 'Revert this skill? First-pass rate dropped after the last update.',
  'skillDiff.outsideWarning': 'Proposed by a session that read outside content. Review every line carefully.',
  'skillDiff.item': 'Linked work item: {item}',
  'skillDiff.diffLabel': 'Proposed SKILL.md diff',
  'skillDiff.approve': 'Approve',
  'skillDiff.revertApprove': 'Revert skill',
  'skillDiff.reject': 'Reject',
  'skillDiff.err.changed': 'This skill changed after the card was made. Nothing was written.',
  'skillDiff.err.stagedChanged': 'The staged skill update changed after the card was made. Nothing was written.',
  'skillDiff.err.stagedMissing': 'The staged skill update is missing. Propose the change again.',
  'skillDiff.err.budget': 'Applying this skill would pass the 4,000-byte always-loaded skill limit. Shorten its description first.',
  'skillDiff.err.secret': 'This skill update contains a secret or credential and was not written.',
  'skillDiff.err.tooLarge': 'This skill update changes more than 60 lines and was not written.',
  'skillDiff.err.encoding': 'The staged skill update is not valid UTF-8 text and was not written.',
};

export const ko = {
  'skillDiff.title': '스킬 업데이트 · {name}',
  'skillDiff.revertTitle': '스킬 되돌리기 · {name}',
  'skillDiff.revertBanner': '이 스킬을 되돌릴까요? 마지막 업데이트 이후 첫 통과율이 떨어졌습니다.',
  'skillDiff.outsideWarning': '외부 콘텐츠를 읽은 세션이 제안했습니다. 모든 줄을 주의 깊게 확인하세요.',
  'skillDiff.item': '연결된 작업 항목: {item}',
  'skillDiff.diffLabel': '제안된 SKILL.md 변경 내역',
  'skillDiff.approve': '승인',
  'skillDiff.revertApprove': '스킬 되돌리기',
  'skillDiff.reject': '거절',
  'skillDiff.err.changed': '이 카드가 만들어진 뒤 스킬이 바뀌었습니다. 아무것도 쓰지 않았습니다.',
  'skillDiff.err.stagedChanged': '이 카드가 만들어진 뒤 준비된 스킬 업데이트가 바뀌었습니다. 아무것도 쓰지 않았습니다.',
  'skillDiff.err.stagedMissing': '준비된 스킬 업데이트 파일이 없습니다. 변경을 다시 제안하세요.',
  'skillDiff.err.budget': '이 스킬을 적용하면 항상 불러오는 스킬 제한인 4,000바이트를 넘습니다. 먼저 설명을 줄이세요.',
  'skillDiff.err.secret': '이 스킬 업데이트에 비밀 정보나 자격 증명이 들어 있어 저장하지 않았습니다.',
  'skillDiff.err.tooLarge': '이 스킬 업데이트는 60줄을 넘게 바꿔 저장하지 않았습니다.',
  'skillDiff.err.encoding': '준비된 스킬 업데이트가 올바른 UTF-8 텍스트가 아니어서 저장하지 않았습니다.',
};

export const ja = {
  'skillDiff.title': 'スキル更新 · {name}',
  'skillDiff.revertTitle': 'スキルを戻す · {name}',
  'skillDiff.revertBanner': 'このスキルを元に戻しますか？前回の更新後、初回通過率が低下しました。',
  'skillDiff.outsideWarning': '外部コンテンツを読み取ったセッションからの提案です。すべての行を慎重に確認してください。',
  'skillDiff.item': '関連ワークアイテム: {item}',
  'skillDiff.diffLabel': '提案された SKILL.md の差分',
  'skillDiff.approve': '承認',
  'skillDiff.revertApprove': 'スキルを戻す',
  'skillDiff.reject': '却下',
  'skillDiff.err.changed': 'カードの作成後にこのスキルが変更されました。何も書き込まれていません。',
  'skillDiff.err.stagedChanged': 'カードの作成後にステージされたスキル更新が変更されました。何も書き込まれていません。',
  'skillDiff.err.stagedMissing': 'ステージされたスキル更新が見つかりません。もう一度変更を提案してください。',
  'skillDiff.err.budget': 'このスキルを適用すると常時読み込まれるスキルの上限 4,000 バイトを超えます。先に説明を短くしてください。',
  'skillDiff.err.secret': 'このスキル更新にはシークレットまたは認証情報が含まれるため、書き込まれませんでした。',
  'skillDiff.err.tooLarge': 'このスキル更新は 60 行を超えて変更しているため、書き込まれませんでした。',
  'skillDiff.err.encoding': 'ステージされたスキル更新が有効な UTF-8 テキストではないため、書き込まれませんでした。',
};

export const zhHans = {
  'skillDiff.title': '技能更新 · {name}',
  'skillDiff.revertTitle': '回滚技能 · {name}',
  'skillDiff.revertBanner': '要回滚此技能吗？上次更新后首次通过率明显下降。',
  'skillDiff.outsideWarning': '此提案来自读取过外部内容的会话，请仔细审查每一行。',
  'skillDiff.item': '关联工作项：{item}',
  'skillDiff.diffLabel': '建议的 SKILL.md 差异',
  'skillDiff.approve': '批准',
  'skillDiff.revertApprove': '回滚技能',
  'skillDiff.reject': '拒绝',
  'skillDiff.err.changed': '此技能在卡片创建后已变更，未写入任何内容。',
  'skillDiff.err.stagedChanged': '暂存的技能更新在卡片创建后已变更，未写入任何内容。',
  'skillDiff.err.stagedMissing': '暂存的技能更新已丢失，请重新提交变更提案。',
  'skillDiff.err.budget': '应用此技能将超过 4,000 字节的常驻技能上限，请先精简描述。',
  'skillDiff.err.secret': '此技能更新包含密钥或凭据，未写入。',
  'skillDiff.err.tooLarge': '此技能更新改动超过 60 行，未写入。',
  'skillDiff.err.encoding': '暂存的技能更新不是有效的 UTF-8 文本，未写入。',
};

export const zhHant = {
  'skillDiff.title': '技能更新 · {name}',
  'skillDiff.revertTitle': '還原技能 · {name}',
  'skillDiff.revertBanner': '要還原此技能嗎？上次更新後首次通過率明顯下降。',
  'skillDiff.outsideWarning': '此提案來自讀取過外部內容的工作階段，請仔細檢查每一行。',
  'skillDiff.item': '關聯工作項目：{item}',
  'skillDiff.diffLabel': '建議的 SKILL.md 差異',
  'skillDiff.approve': '核准',
  'skillDiff.revertApprove': '還原技能',
  'skillDiff.reject': '拒絕',
  'skillDiff.err.changed': '此技能在卡片建立後已變更，未寫入任何內容。',
  'skillDiff.err.stagedChanged': '暫存的技能更新在卡片建立後已變更，未寫入任何內容。',
  'skillDiff.err.stagedMissing': '暫存的技能更新已遺失，請重新提出變更。',
  'skillDiff.err.budget': '套用此技能將超過 4,000 位元組的常駐技能上限，請先精簡描述。',
  'skillDiff.err.secret': '此技能更新包含密鑰或憑證，未寫入。',
  'skillDiff.err.tooLarge': '此技能更新變動超過 60 行，未寫入。',
  'skillDiff.err.encoding': '暫存的技能更新不是有效的 UTF-8 文字，未寫入。',
};

export const es = {
  'skillDiff.title': 'Actualización de skill · {name}',
  'skillDiff.revertTitle': 'Revertir skill · {name}',
  'skillDiff.revertBanner': '¿Revertir este skill? La tasa de aprobación al primer intento bajó tras el último cambio.',
  'skillDiff.outsideWarning': 'Propuesto por una sesión que leyó contenido externo. Revisa cada línea con cuidado.',
  'skillDiff.item': 'Elemento de trabajo vinculado: {item}',
  'skillDiff.diffLabel': 'Diferencias propuestas en SKILL.md',
  'skillDiff.approve': 'Aprobar',
  'skillDiff.revertApprove': 'Revertir skill',
  'skillDiff.reject': 'Rechazar',
  'skillDiff.err.changed': 'Este skill cambió después de crear la tarjeta. No se escribió nada.',
  'skillDiff.err.stagedChanged': 'La actualización preparada cambió después de crear la tarjeta. No se escribió nada.',
  'skillDiff.err.stagedMissing': 'Falta la actualización preparada del skill. Vuelve a proponer el cambio.',
  'skillDiff.err.budget': 'Aplicar este skill superaría el límite de 4,000 bytes cargados siempre. Acorta primero su descripción.',
  'skillDiff.err.secret': 'Esta actualización del skill contiene un secreto o credencial y no se escribió.',
  'skillDiff.err.tooLarge': 'Esta actualización del skill cambia más de 60 líneas y no se escribió.',
  'skillDiff.err.encoding': 'La actualización preparada del skill no es texto UTF-8 válido y no se escribió.',
};

export const fr = {
  'skillDiff.title': 'Mise à jour de skill · {name}',
  'skillDiff.revertTitle': 'Rétablir le skill · {name}',
  'skillDiff.revertBanner': 'Rétablir ce skill ? Le taux de réussite au premier passage a chuté après la dernière mise à jour.',
  'skillDiff.outsideWarning': 'Proposé par une session ayant lu du contenu externe. Vérifiez chaque ligne attentivement.',
  'skillDiff.item': 'Élément de travail lié : {item}',
  'skillDiff.diffLabel': 'Diff SKILL.md proposé',
  'skillDiff.approve': 'Approuver',
  'skillDiff.revertApprove': 'Rétablir le skill',
  'skillDiff.reject': 'Refuser',
  'skillDiff.err.changed': 'Ce skill a changé après la création de la carte. Rien n’a été écrit.',
  'skillDiff.err.stagedChanged': 'La mise à jour préparée a changé après la création de la carte. Rien n’a été écrit.',
  'skillDiff.err.stagedMissing': 'La mise à jour préparée du skill est introuvable. Proposez à nouveau la modification.',
  'skillDiff.err.budget': 'Appliquer ce skill dépasserait la limite de 4 000 octets toujours chargés. Raccourcissez d’abord sa description.',
  'skillDiff.err.secret': 'Cette mise à jour de skill contient un secret ou un identifiant et n’a pas été écrite.',
  'skillDiff.err.tooLarge': 'Cette mise à jour de skill modifie plus de 60 lignes et n’a pas été écrite.',
  'skillDiff.err.encoding': 'La mise à jour préparée du skill n’est pas un texte UTF-8 valide et n’a pas été écrite.',
};

export const pt = {
  'skillDiff.title': 'Atualização de skill · {name}',
  'skillDiff.revertTitle': 'Reverter skill · {name}',
  'skillDiff.revertBanner': 'Reverter este skill? A taxa de aprovação na primeira tentativa caiu após a última atualização.',
  'skillDiff.outsideWarning': 'Proposto por uma sessão que leu conteúdo externo. Revise cada linha com atenção.',
  'skillDiff.item': 'Item de trabalho vinculado: {item}',
  'skillDiff.diffLabel': 'Diff proposto para SKILL.md',
  'skillDiff.approve': 'Aprovar',
  'skillDiff.revertApprove': 'Reverter skill',
  'skillDiff.reject': 'Rejeitar',
  'skillDiff.err.changed': 'Este skill mudou depois que o cartão foi criado. Nada foi gravado.',
  'skillDiff.err.stagedChanged': 'A atualização preparada mudou depois que o cartão foi criado. Nada foi gravado.',
  'skillDiff.err.stagedMissing': 'A atualização preparada do skill não foi encontrada. Proponha a alteração novamente.',
  'skillDiff.err.budget': 'Aplicar este skill ultrapassaria o limite de 4.000 bytes sempre carregados. Encurte a descrição primeiro.',
  'skillDiff.err.secret': 'Esta atualização de skill contém um segredo ou credencial e não foi gravada.',
  'skillDiff.err.tooLarge': 'Esta atualização de skill altera mais de 60 linhas e não foi gravada.',
  'skillDiff.err.encoding': 'A atualização preparada do skill não é texto UTF-8 válido e não foi gravada.',
};
