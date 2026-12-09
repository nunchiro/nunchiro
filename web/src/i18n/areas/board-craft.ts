// BRD-1 (board visual craft): the card's "+N" chip fold button and the To do column fold.
declare module '../index' {
  interface AreaKeys {
    "board.chips.more": true;
    "board.chips.less": true;
    "board.chips.sep": true;
    "board.col.fold": true;
    "board.col.unfold": true;
  }
}

export const en = {
  "board.chips.more": "Show {n} more: {list}",
  "board.chips.less": "Show fewer",
  "board.chips.sep": ", ",
  "board.col.fold": "Collapse {column}",
  "board.col.unfold": "Expand {column}",
};
export const ko = {
  "board.chips.more": "{n}개 더 보기: {list}",
  "board.chips.less": "접기",
  "board.chips.sep": ", ",
  "board.col.fold": "{column} 접기",
  "board.col.unfold": "{column} 펼치기",
};
export const ja = {
  "board.chips.more": "さらに {n} 件を表示：{list}",
  "board.chips.less": "折りたたむ",
  "board.chips.sep": "、",
  "board.col.fold": "{column}を折りたたむ",
  "board.col.unfold": "{column}を展開",
};
export const zhHans = {
  "board.chips.more": "再显示 {n} 项：{list}",
  "board.chips.less": "收起",
  "board.chips.sep": "、",
  "board.col.fold": "折叠{column}",
  "board.col.unfold": "展开{column}",
};
export const zhHant = {
  "board.chips.more": "再顯示 {n} 項：{list}",
  "board.chips.less": "收合",
  "board.chips.sep": "、",
  "board.col.fold": "收合{column}",
  "board.col.unfold": "展開{column}",
};
export const es = {
  "board.chips.more": "Mostrar {n} más: {list}",
  "board.chips.less": "Mostrar menos",
  "board.chips.sep": ", ",
  "board.col.fold": "Contraer {column}",
  "board.col.unfold": "Expandir {column}",
};
export const fr = {
  "board.chips.more": "Afficher {n} de plus : {list}",
  "board.chips.less": "Afficher moins",
  "board.chips.sep": ", ",
  "board.col.fold": "Replier {column}",
  "board.col.unfold": "Déplier {column}",
};
export const pt = {
  "board.chips.more": "Mostrar mais {n}: {list}",
  "board.chips.less": "Mostrar menos",
  "board.chips.sep": ", ",
  "board.col.fold": "Recolher {column}",
  "board.col.unfold": "Expandir {column}",
};
