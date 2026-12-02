// Ticket 1005: the card for a teammate's memory file past the 6 KB its brief quotes (decisions/DecisionsWidget.tsx
// `TidyCard`). English only (owner rule 11-21: the other languages get one pass before the public release; a missing
// key shows English).
declare module '../index' {
  interface AreaKeys {
    'tidy.title': true;
    'tidy.why': true;
    'tidy.yes': true;
  }
}

export const en = {
  'tidy.title': "{name}'s {file} is too long",
  'tidy.why': "It is over the 6 KB a brief quotes, so the rest does not reach {name}. Let {name} tidy it?",
  'tidy.yes': 'Tidy it',
};

export const ko = {
  'tidy.title': '{name}의 {file}이(가) 너무 깁니다',
  'tidy.why': '브리핑이 인용하는 6 KB를 넘어, 나머지는 {name}에게 닿지 않습니다. {name}이(가) 정리하게 하시겠습니까?',
  'tidy.yes': '정리하기',
};

export const ja = {
  'tidy.title': '{name} の {file} が長すぎます',
  'tidy.why': 'ブリーフが引用する 6 KB を超えているため、残りは {name} に届きません。{name} に整理してもらいますか？',
  'tidy.yes': '整理する',
};

export const zhHans = {
  'tidy.title': '{name} 的 {file} 太长',
  'tidy.why': '它超过了任务说明引用的 6 KB 上限，因此超出部分不会传给 {name}。让 {name} 整理它？',
  'tidy.yes': '整理',
};

export const zhHant = {
  'tidy.title': '{name} 的 {file} 太長了',
  'tidy.why': '它超過了任務說明會引用的 6 KB，因此其餘內容無法傳到 {name}。要讓 {name} 整理它嗎？',
  'tidy.yes': '整理',
};

export const es = {
  'tidy.title': '{file} de {name} es demasiado largo',
  'tidy.why': 'Supera los 6 KB que cita un encargo, así que el resto no llega a {name}. ¿Dejar que {name} lo ordene?',
  'tidy.yes': 'Ordenarlo',
};

export const fr = {
  'tidy.title': 'Le fichier {file} de {name} est trop long',
  'tidy.why': 'Il dépasse les 6 Ko qu’une consigne cite, le reste n’atteint donc pas {name}. Laisser {name} le ranger ?',
  'tidy.yes': 'Le ranger',
};

export const pt = {
  'tidy.title': 'O {file} de {name} está longo demais',
  'tidy.why': 'Ele passa dos 6 KB que as instruções citam, então o resto não chega a {name}. Deixar {name} arrumá-lo?',
  'tidy.yes': 'Arrumar',
};
