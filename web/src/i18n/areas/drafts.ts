// V2.5-15 draft stash (needs 139): the composer's Stash and Stashed drafts controls.
declare module '../index' {
  interface AreaKeys {
    'drafts.stash': true;
    'drafts.open': true;
    'drafts.title': true;
    'drafts.apply': true;
    'drafts.discard': true;
    'drafts.none': true;
    'drafts.imagesOnly': true;
    'drafts.images': true;
    'drafts.noRoom': true;
    'drafts.dropped': true;
    'drafts.unreadable': true;
  }
}

export const en = {
  'drafts.stash': 'Save this draft for later',
  'drafts.open': 'Saved drafts ({n})',
  'drafts.title': 'Saved drafts',
  'drafts.apply': 'Apply',
  'drafts.discard': 'Discard',
  "drafts.none": "No saved drafts. Write a message, then press Save this draft for later.",
  'drafts.imagesOnly': 'image only',
  'drafts.images': '{n} image(s)',
  'drafts.noRoom': 'Not enough room for these images in this message',
  'drafts.dropped': 'Not kept: {names}',
  'drafts.unreadable': 'Could not be read back: {names}',
};
export const ko = {
  'drafts.stash': '이 초안 보관',
  'drafts.open': '보관한 초안 ({n})',
  'drafts.title': '보관한 초안',
  'drafts.apply': '적용',
  'drafts.discard': '버리기',
  "drafts.none": '보관한 초안이 없습니다. 메시지를 쓴 뒤 “이 초안 보관”을 누르세요.',
  'drafts.imagesOnly': '이미지만',
  'drafts.images': '이미지 {n}개',
  'drafts.noRoom': '이 메시지에 이미지를 더 붙일 수 없습니다',
  'drafts.dropped': '보관하지 못함: {names}',
  'drafts.unreadable': '다시 읽지 못함: {names}',
};
export const ja = {
  'drafts.stash': 'この下書きを退避',
  'drafts.open': '退避した下書き（{n}）',
  'drafts.title': '退避した下書き',
  'drafts.apply': '適用',
  'drafts.discard': '破棄',
  "drafts.none": '退避した下書きはありません。メッセージを書いて「この下書きを退避」を押してください。',
  'drafts.imagesOnly': '画像のみ',
  'drafts.images': '画像 {n} 枚',
  'drafts.noRoom': 'このメッセージにはこれ以上画像を添付できません',
  'drafts.dropped': '保持できませんでした：{names}',
  'drafts.unreadable': '読み戻せませんでした：{names}',
};
export const zhHans = {
  'drafts.stash': '暂存此草稿',
  'drafts.open': '暂存的草稿 ({n})',
  'drafts.title': '暂存的草稿',
  'drafts.apply': '应用',
  'drafts.discard': '丢弃',
  "drafts.none": '没有暂存的草稿。先写一条消息，再点“暂存此草稿”。',
  'drafts.imagesOnly': '仅图片',
  'drafts.images': '{n} 张图片',
  'drafts.noRoom': '此消息放不下这些图片',
  'drafts.dropped': '未保留：{names}',
  'drafts.unreadable': '无法读回：{names}',
};
export const zhHant = {
  'drafts.stash': '暫存此草稿',
  'drafts.open': '暫存的草稿（{n}）',
  'drafts.title': '暫存的草稿',
  'drafts.apply': '套用',
  'drafts.discard': '捨棄',
  "drafts.none": '沒有暫存的草稿。先寫一則訊息，再按「暫存此草稿」。',
  'drafts.imagesOnly': '僅圖片',
  'drafts.images': '{n} 張圖片',
  'drafts.noRoom': '此訊息放不下這些圖片',
  'drafts.dropped': '未保留：{names}',
  'drafts.unreadable': '無法讀回：{names}',
};
export const es = {
  'drafts.stash': 'Guardar este borrador para más tarde',
  'drafts.open': 'Borradores guardados ({n})',
  'drafts.title': 'Borradores guardados',
  'drafts.apply': 'Aplicar',
  'drafts.discard': 'Descartar',
  "drafts.none": 'No hay borradores guardados. Escribe un mensaje y pulsa Guardar este borrador para más tarde.',
  'drafts.imagesOnly': 'solo imágenes',
  'drafts.images': '{n} imagen(es)',
  'drafts.noRoom': 'No caben estas imágenes en este mensaje',
  'drafts.dropped': 'No guardado: {names}',
  'drafts.unreadable': 'No se pudo recuperar: {names}',
};
export const fr = {
  'drafts.stash': 'Mettre ce brouillon de côté',
  'drafts.open': 'Brouillons mis de côté ({n})',
  'drafts.title': 'Brouillons mis de côté',
  'drafts.apply': 'Appliquer',
  'drafts.discard': 'Supprimer',
  "drafts.none": "Aucun brouillon mis de côté. Écrivez un message, puis appuyez sur Mettre ce brouillon de côté.",
  'drafts.imagesOnly': 'images seules',
  'drafts.images': '{n} image(s)',
  'drafts.noRoom': 'Pas assez de place pour ces images dans ce message',
  'drafts.dropped': 'Non conservé : {names}',
  'drafts.unreadable': 'Illisible au retour : {names}',
};
export const pt = {
  'drafts.stash': 'Guardar este rascunho',
  'drafts.open': 'Rascunhos guardados ({n})',
  'drafts.title': 'Rascunhos guardados',
  'drafts.apply': 'Aplicar',
  'drafts.discard': 'Descartar',
  "drafts.none": "Nada guardado. Escreva uma mensagem e clique em Guardar este rascunho.",
  'drafts.imagesOnly': 'só imagens',
  'drafts.images': 'imagens: {n}',
  'drafts.noRoom': 'Não há espaço para estas imagens nesta mensagem',
  'drafts.dropped': 'Não guardado: {names}',
  'drafts.unreadable': 'Não foi possível recuperar: {names}',
};
