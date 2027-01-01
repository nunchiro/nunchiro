// v25-new-tab-leftovers (ticket 297 item 8): the Stop confirmation asked before a running agent ends (StopAsk in NewSession.tsx).
declare module '../index' {
  interface AreaKeys extends Record<keyof typeof en, true> {}
}

export const en = {
  "stopAsk.title": "Stop {name}?",
  "stopAsk.text": "The agent ends now. Its chat stays readable here.",
  "stopAsk.acp": "The agent ends now. The chat stays visible until you reload the window. Continue can bring the messages back.",
  "stopAsk.acpNoContinue": "The agent ends now. The chat stays visible until you reload the window. You can’t open it again later.",
  "stopAsk.cancel": "Cancel",
  "stopAsk.stop": "Stop",
};

export const ko = {
  "stopAsk.title": "{name}을(를) 중지하시겠습니까?",
  "stopAsk.text": "에이전트가 지금 종료됩니다. 대화는 여기서 계속 읽을 수 있습니다.",
  "stopAsk.acp": "에이전트가 지금 종료됩니다. 창을 다시 불러올 때까지 대화가 화면에 남습니다. “이어서 하기”를 누르면 메시지가 다시 표시될 수 있습니다.",
  "stopAsk.acpNoContinue": "에이전트가 지금 종료됩니다. 창을 다시 불러올 때까지 대화가 화면에 남습니다. 나중에는 이 대화를 다시 열 수 없습니다.",
  "stopAsk.cancel": "취소",
  "stopAsk.stop": "중지",
};

export const ja = {
  "stopAsk.title": "{name} を停止しますか？",
  "stopAsk.text": "エージェントはすぐに終了します。チャットはここで引き続き読めます。",
  "stopAsk.acp": "エージェントは今すぐ終了します。ウィンドウを再読み込みするまでチャットは表示されたままです。「続ける」を選ぶと、メッセージを再表示できる場合があります。",
  "stopAsk.acpNoContinue": "エージェントは今すぐ終了します。ウィンドウを再読み込みするまでチャットは表示されたままです。後でこのチャットを開き直すことはできません。",
  "stopAsk.cancel": "キャンセル",
  "stopAsk.stop": "停止",
};

export const zhHans = {
  "stopAsk.title": "停止 {name}？",
  "stopAsk.text": "代理将立即结束。其对话仍可在此阅读。",
  "stopAsk.acp": "代理将立即停止。重新加载窗口前，对话仍会显示。选择“继续”后，消息可能会重新显示。",
  "stopAsk.acpNoContinue": "代理将立即停止。重新加载窗口前，对话仍会显示。之后无法再次打开此对话。",
  "stopAsk.cancel": "取消",
  "stopAsk.stop": "停止",
};

export const zhHant = {
  "stopAsk.title": "停止 {name}？",
  "stopAsk.text": "代理將立即結束。其對話仍可在此閱讀。",
  "stopAsk.acp": "代理將立即停止。重新載入視窗前，對話仍會顯示。選擇「繼續」後，訊息可能會重新顯示。",
  "stopAsk.acpNoContinue": "代理將立即停止。重新載入視窗前，對話仍會顯示。之後無法再次開啟此對話。",
  "stopAsk.cancel": "取消",
  "stopAsk.stop": "停止",
};

export const es = {
  "stopAsk.title": "¿Detener {name}?",
  "stopAsk.text": "El agente termina ahora. Su chat sigue siendo legible aquí.",
  "stopAsk.acp": "El agente se detiene ahora. El chat sigue visible hasta que recargues la ventana. Al elegir “Continuar”, los mensajes pueden volver a aparecer.",
  "stopAsk.acpNoContinue": "El agente se detiene ahora. El chat sigue visible hasta que recargues la ventana. No podrás volver a abrirlo más tarde.",
  "stopAsk.cancel": "Cancelar",
  "stopAsk.stop": "Detener",
};

export const fr = {
  "stopAsk.title": "Arrêter {name} ?",
  "stopAsk.text": "L’agent s’arrête maintenant. Sa conversation reste lisible ici.",
  "stopAsk.acp": "L’agent s’arrête maintenant. La conversation reste visible jusqu’au rechargement de la fenêtre. En choisissant « Continuer », vous pouvez retrouver les messages.",
  "stopAsk.acpNoContinue": "L’agent s’arrête maintenant. La conversation reste visible jusqu’au rechargement de la fenêtre. Vous ne pourrez pas la rouvrir plus tard.",
  "stopAsk.cancel": "Annuler",
  "stopAsk.stop": "Arrêter",
};

export const pt = {
  "stopAsk.title": "Parar {name}?",
  "stopAsk.text": "O agente termina agora. A conversa continua legível aqui.",
  "stopAsk.acp": "O agente para agora. A conversa fica visível até você recarregar a janela. Ao escolher “Continuar”, as mensagens podem voltar a aparecer.",
  "stopAsk.acpNoContinue": "O agente para agora. A conversa fica visível até você recarregar a janela. Você não poderá abri-la novamente mais tarde.",
  "stopAsk.cancel": "Cancelar",
  "stopAsk.stop": "Parar",
};
