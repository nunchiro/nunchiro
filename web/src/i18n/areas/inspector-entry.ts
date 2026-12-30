// OD28-01e: the Inspector's target bar (the session shown, its pin, the wide-window switch) and a split pane's ⓘ.
// English only until the one translation pass (ticket 281).
declare module '../index' {
  interface AreaKeys {
    'inspector.target.label': true;
    'inspector.target.pin': true;
    'inspector.target.unpin': true;
    'inspector.target.gone': true;
    'inspector.target.float': true;
    'inspector.target.dock': true;
    'inspector.target.auto': true;
    'inspector.target.autoShort': true;
    'inspector.target.autoTip': true;
    'inspector.splitOpen': true;
  }
}

export const en = {
  'inspector.target.label': "Session shown",
  'inspector.target.pin': "Keep showing {name}",
  'inspector.target.unpin': "Follow the session in focus",
  'inspector.target.gone': "Pinned session is gone",
  'inspector.target.float': "Float beside the chat",
  'inspector.target.dock': "Dock again",
  'inspector.target.auto': "Open on wide windows",
  'inspector.target.autoShort': "Auto",
  'inspector.target.autoTip': "Open the Inspector by itself when the window is {px} px or wider and nothing else is open on its side",
  'inspector.splitOpen': "Show {name} in the Inspector",
};
export const ko = {
  'inspector.target.float': "채팅 옆에 띄우기",
  'inspector.target.dock': "다시 사이드바로",
};
export const ja = {
  'inspector.target.float': "チャットの横に浮かべる",
  'inspector.target.dock': "サイドバーに戻す",
};
export const zhHans = {
  'inspector.target.float': "浮动显示在聊天旁边",
  'inspector.target.dock': "放回侧边栏",
};
export const zhHant = {
  'inspector.target.float': "浮動顯示在聊天旁邊",
  'inspector.target.dock': "放回側邊欄",
};
export const es = {
  'inspector.target.float': "Mostrar flotante junto al chat",
  'inspector.target.dock': "Volver a la barra lateral",
};
export const fr = {
  'inspector.target.float': "Afficher flottant à côté de la discussion",
  'inspector.target.dock': "Remettre dans la barre latérale",
};
export const pt = {
  'inspector.target.float': "Mostrar flutuante ao lado da conversa",
  'inspector.target.dock': "Voltar para a barra lateral",
};
