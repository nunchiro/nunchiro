// Needs you tray strings (all 8 languages).
declare module '../index' {
  interface AreaKeys {
    'shell.widget.needs_you': true;
    'rest.layout.note.needs_you': true;
    'needsYou.empty': true;
    'needsYou.backToDraft': true;
    'needsYou.backToDraftTip': true;
  }
}

export const en = {
  'shell.widget.needs_you': 'Needs you',
  'rest.layout.note.needs_you': 'always-reserved tray',
  'needsYou.empty': 'Nothing needs you',
  'needsYou.backToDraft': 'Back to draft',
  'needsYou.backToDraftTip': 'Return to your stashed draft and cursor position',
};

export const ko = {
  'shell.widget.needs_you': '확인 필요',
  'rest.layout.note.needs_you': '항상 고정된 트레이',
  'needsYou.empty': '확인할 항목 없음',
  'needsYou.backToDraft': '작성 중이던 글로',
  'needsYou.backToDraftTip': '임시 보관한 초안과 커서 위치로 돌아갑니다',
};

export const ja = {
  'shell.widget.needs_you': '要対応',
  'rest.layout.note.needs_you': '常設トレイ',
  'needsYou.empty': '対応が必要な項目はありません',
  'needsYou.backToDraft': '下書きに戻る',
  'needsYou.backToDraftTip': '退避した下書きとカーソル位置に戻ります',
};

export const zhHans = {
  'shell.widget.needs_you': '需要你',
  'rest.layout.note.needs_you': '固定预留托盘',
  'needsYou.empty': '暂无需要你的项目',
  'needsYou.backToDraft': '返回草稿',
  'needsYou.backToDraftTip': '回到暂存的草稿和光标位置',
};

export const zhHant = {
  'shell.widget.needs_you': '需要你',
  'rest.layout.note.needs_you': '固定預留托盤',
  'needsYou.empty': '目前沒有需要你的項目',
  'needsYou.backToDraft': '返回草稿',
  'needsYou.backToDraftTip': '回到暫存的草稿與游標位置',
};

export const es = {
  'shell.widget.needs_you': 'Te necesita',
  'rest.layout.note.needs_you': 'bandeja siempre reservada',
  'needsYou.empty': 'Nada te necesita',
  'needsYou.backToDraft': 'Volver al borrador',
  'needsYou.backToDraftTip': 'Regresa al borrador guardado y a la posición del cursor',
};

export const fr = {
  'shell.widget.needs_you': 'À traiter',
  'rest.layout.note.needs_you': 'zone toujours réservée',
  'needsYou.empty': 'Rien ne vous attend',
  'needsYou.backToDraft': 'Retour au brouillon',
  'needsYou.backToDraftTip': 'Revenir au brouillon mis de côté et à la position du curseur',
};

export const pt = {
  'shell.widget.needs_you': 'Precisa de você',
  'rest.layout.note.needs_you': 'bandeja sempre reservada',
  'needsYou.empty': 'Nada precisa de você',
  'needsYou.backToDraft': 'Voltar ao rascunho',
  'needsYou.backToDraftTip': 'Retornar ao rascunho guardado e à posição do cursor',
};
