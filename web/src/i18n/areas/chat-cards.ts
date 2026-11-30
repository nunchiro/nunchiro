// Ticket 1057: the changed-files card's fold and the artifact card's fold. English only until ticket 1035 (the prefix is
// not chat.*, whose English text tests/i18n-chat-catalogue.spec.ts pins one by one).
declare module '../index' {
  interface AreaKeys {
    'cards.moreFiles': true;
    'cards.fewer': true;
    'cards.oneFile': true;
    'cards.fold': true;
    'cards.unfold': true;
    'cards.teamUpdate': true;
  }
}

export const en = {
  'cards.moreFiles': '{n} more files',
  'cards.fewer': 'Show fewer',
  'cards.oneFile': '1 file changed, {added} added, {removed} removed, this turn',
  'cards.fold': 'Fold the preview',
  'cards.unfold': 'Show the preview',
  'cards.teamUpdate': 'Team update', // ticket 1085: the quiet row of only the core's heartbeat or nudge lines
};

export const ko = {
  'cards.moreFiles': '파일 {n}개 더',
  'cards.fewer': '접기',
  'cards.oneFile': '이번 턴에 파일 1개 변경, {added}줄 추가, {removed}줄 삭제',
  'cards.fold': '미리보기 접기',
  'cards.unfold': '미리보기 펼치기',
  'cards.teamUpdate': '팀 업데이트',
};

export const ja = {
  'cards.moreFiles': 'ほか {n} 件のファイル',
  'cards.fewer': '表示を減らす',
  'cards.oneFile': 'このターンで 1 ファイル変更、{added} 追加、{removed} 削除',
  'cards.fold': 'プレビューを折りたたむ',
  'cards.unfold': 'プレビューを表示',
  'cards.teamUpdate': 'チームの更新情報',
};

export const zhHans = {
  'cards.moreFiles': '还有 {n} 个文件',
  'cards.fewer': '显示更少',
  'cards.oneFile': '本轮更改了 1 个文件，新增 {added}，删除 {removed}',
  'cards.fold': '折叠预览',
  'cards.unfold': '显示预览',
  'cards.teamUpdate': '团队动态',
};

export const zhHant = {
  'cards.moreFiles': '還有 {n} 個檔案',
  'cards.fewer': '顯示較少',
  'cards.oneFile': '這一輪變更了 1 個檔案，新增 {added}、刪除 {removed}',
  'cards.fold': '收合預覽',
  'cards.unfold': '顯示預覽',
  'cards.teamUpdate': '團隊更新',
};

export const es = {
  'cards.moreFiles': '{n} archivos más',
  'cards.fewer': 'Mostrar menos',
  'cards.oneFile': '1 archivo cambiado, {added} añadidas, {removed} eliminadas, en este turno',
  'cards.fold': 'Plegar la vista previa',
  'cards.unfold': 'Mostrar la vista previa',
  'cards.teamUpdate': 'Novedades del equipo',
};

export const fr = {
  'cards.moreFiles': '{n} fichiers de plus',
  'cards.fewer': 'Afficher moins',
  'cards.oneFile': '1 fichier modifié, {added} ajoutées, {removed} supprimées, ce tour',
  'cards.fold': 'Replier l’aperçu',
  'cards.unfold': 'Afficher l’aperçu',
  'cards.teamUpdate': 'Nouvelles de l’équipe',
};

export const pt = {
  'cards.moreFiles': 'Mais {n} arquivos',
  'cards.fewer': 'Mostrar menos',
  'cards.oneFile': '1 arquivo alterado, {added} adicionadas, {removed} removidas, neste turno',
  'cards.fold': 'Recolher a prévia',
  'cards.unfold': 'Mostrar a prévia',
  'cards.teamUpdate': 'Atualização da equipe',
};
