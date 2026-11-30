// Ticket 1130 B-L5 C7 (owner 11-25 Q3, mockup docs/design/first-use-b-1130): Quick setup's line under the Folder row when
// a Mac with no Claude or Codex history starts its first session in Assistants. English only until the release language pass.
declare module '../index' {
  interface AreaKeys {
    'firstUse1130.homeLine': true;
    'firstUse1130.homeLineEnd': true;
  }
}

export const en = {
  // The button between the two parts is "Choose folder…" (firstUse.choose).
  'firstUse1130.homeLine': 'No project yet: this runs in Assistants.',
  'firstUse1130.homeLineEnd': 'to work on code.',
};

export const ko = {
  'firstUse1130.homeLine': '아직 프로젝트가 없습니다: 비서에서 실행됩니다.',
  'firstUse1130.homeLineEnd': '코드 작업을 하려면.',
};

export const ja = {
  'firstUse1130.homeLine': 'プロジェクトはまだありません：これはアシスタントで実行されます。',
  'firstUse1130.homeLineEnd': 'コードで作業するには。',
};

export const zhHans = {
  'firstUse1130.homeLine': '还没有项目：这会在“助理”中运行。',
  'firstUse1130.homeLineEnd': '以处理代码。',
};

export const zhHant = {
  'firstUse1130.homeLine': '還沒有專案：這會在「助理」中執行。',
  'firstUse1130.homeLineEnd': '以處理程式碼。',
};

export const es = {
  'firstUse1130.homeLine': 'Aún no hay proyectos: esto se ejecuta en Asistentes.',
  'firstUse1130.homeLineEnd': 'para trabajar en código.',
};

export const fr = {
  'firstUse1130.homeLine': 'Pas encore de projet : ceci s’exécute dans Assistants.',
  'firstUse1130.homeLineEnd': 'pour travailler sur du code.',
};

export const pt = {
  'firstUse1130.homeLine': 'Nenhum projeto ainda: isto é executado em Assistentes.',
  'firstUse1130.homeLineEnd': 'para trabalhar em código.',
};
