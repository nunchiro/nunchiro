// The test message of an agent's row in Settings > Accounts (settings/accounts/acpTry.tsx); mockup
// docs/design/agent-kinds-m7/index.html, sections 3 and 11.
declare module '../index' {
  interface AreaKeys {
    'providersTry.title': true;
    'providersTry.sends': true;
    'providersTry.costs': true;
    'providersTry.send': true;
    'providersTry.again': true;
    'providersTry.waiting': true;
    'providersTry.cancel': true;
    'providersTry.answered': true;
    'providersTry.receipt': true;
    'providersTry.today': true;
    'providersTry.fail.no_answer': true;
    'providersTry.fail.no_answer.next': true;
    'providersTry.fail.not_signed_in': true;
    'providersTry.fail.error': true;
    'providersTry.fail.empty': true;
    'providersTry.fail.no_end': true;
    'providersTry.chip.none': true;
    'providersTry.chip.today': true;
    'providersTry.chip.days.one': true;
    'providersTry.chip.days.other': true;
    'providersTry.chip.version': true;
    'providersTry.chip.failed': true;
  }
}

export const en = {
  'providersTry.title': 'Test',
  'providersTry.sends': 'Sends “Reply with the one word: ready.” in an empty folder.',
  'providersTry.costs': 'It uses a little of your {agent} allowance. Anything the agent asks permission for is refused.',
  'providersTry.send': 'Send a test message',
  'providersTry.again': 'Send again',
  'providersTry.waiting': 'Waiting for {agent} to answer…',
  'providersTry.cancel': 'Cancel',
  'providersTry.answered': 'Answered “{text}” in {seconds} s.',
  'providersTry.receipt': 'Message sent · answer read · turn ended · {agent} {version} · {when}',
  'providersTry.today': 'today {time}',
  'providersTry.fail.no_answer': 'No answer in 60 seconds.',
  'providersTry.fail.no_answer.next': 'The agent connected but did not answer. Check your plan’s limit, or try again.',
  'providersTry.fail.not_signed_in': '{agent} is not signed in.',
  'providersTry.fail.error': '{agent} answered with an error: “{text}”',
  'providersTry.fail.empty': '{agent} sent an empty answer.',
  'providersTry.fail.no_end': '{agent} stopped before the turn ended.',
  'providersTry.chip.none': 'Not tried',
  'providersTry.chip.today': 'Answered today',
  'providersTry.chip.days.one': 'Answered 1 day ago',
  'providersTry.chip.days.other': 'Answered {n} days ago',
  'providersTry.chip.version': 'Not tried on {version}',
  'providersTry.chip.failed': 'Test failed',
};

export const ko = {
  'providersTry.title': '테스트',
  'providersTry.sends': '빈 폴더에서 “Reply with the one word: ready.”를 보냅니다.',
  'providersTry.costs': '{agent} 사용량을 조금 씁니다. 에이전트가 권한을 요청하는 것은 모두 거부합니다.',
  'providersTry.send': '테스트 메시지 보내기',
  'providersTry.again': '다시 보내기',
  'providersTry.waiting': '{agent}의 답을 기다리는 중…',
  'providersTry.cancel': '취소',
  'providersTry.answered': '{seconds}초 만에 “{text}”(이)라고 답했습니다.',
  'providersTry.receipt': '메시지 보냄 · 답 읽음 · 턴 끝남 · {agent} {version} · {when}',
  'providersTry.today': '오늘 {time}',
  'providersTry.fail.no_answer': '60초 안에 답이 없습니다.',
  'providersTry.fail.no_answer.next': '에이전트가 연결되었지만 답하지 않았습니다. 요금제 한도를 확인하거나 다시 시도하세요.',
  'providersTry.fail.not_signed_in': '{agent}에 로그인하지 않았습니다.',
  'providersTry.fail.error': '{agent}이(가) 오류로 답했습니다: “{text}”',
  'providersTry.fail.empty': '{agent}이(가) 빈 답을 보냈습니다.',
  'providersTry.fail.no_end': '{agent}이(가) 턴이 끝나기 전에 멈췄습니다.',
  'providersTry.chip.none': '테스트 안 함',
  'providersTry.chip.today': '오늘 답함',
  'providersTry.chip.days.one': '1일 전 답함',
  'providersTry.chip.days.other': '{n}일 전 답함',
  'providersTry.chip.version': '{version}에서 테스트 안 함',
  'providersTry.chip.failed': '테스트 실패',
};

export const ja = {
  'providersTry.title': 'テスト',
  'providersTry.sends': '空のフォルダーで短いテストメッセージを送信し、「ready」の 1 語の返答を待ちます。',
  'providersTry.costs': '{agent} の利用枠を少し使います。エージェントが求める許可はすべて拒否されます。',
  'providersTry.send': 'テストメッセージを送信',
  'providersTry.again': 'もう一度送信',
  'providersTry.waiting': '{agent} の応答を待っています…',
  'providersTry.cancel': 'キャンセル',
  'providersTry.answered': '{seconds} 秒で「{text}」と応答しました。',
  'providersTry.receipt': 'メッセージ送信 · 応答を読み取り · ターン終了 · {agent} {version} · {when}',
  'providersTry.today': '今日 {time}',
  'providersTry.fail.no_answer': '60 秒以内に応答がありません。',
  'providersTry.fail.no_answer.next': 'エージェントは接続しましたが、応答しませんでした。プランの上限を確認するか、もう一度試してください。',
  'providersTry.fail.not_signed_in': '{agent} にログインしていません。',
  'providersTry.fail.error': '{agent} がエラーで応答しました：「{text}」',
  'providersTry.fail.empty': '{agent} が空の応答を送りました。',
  'providersTry.fail.no_end': '{agent} はターンの終了前に停止しました。',
  'providersTry.chip.none': '未テスト',
  'providersTry.chip.today': '今日応答',
  'providersTry.chip.days.one': '1 日前に応答',
  'providersTry.chip.days.other': '{n} 日前に応答',
  'providersTry.chip.version': '{version} では未テスト',
  'providersTry.chip.failed': 'テスト失敗',
};

export const zhHans = {
  'providersTry.title': '测试',
  'providersTry.sends': '在一个空文件夹中发送一条简短的测试消息，并等待只含一个词“ready”的回复。',
  'providersTry.costs': '这会用掉你 {agent} 额度中的一小部分。代理请求的任何权限都会被拒绝。',
  'providersTry.send': '发送测试消息',
  'providersTry.again': '再次发送',
  'providersTry.waiting': '正在等待 {agent} 回应…',
  'providersTry.cancel': '取消',
  'providersTry.answered': '在 {seconds} 秒内回应了“{text}”。',
  'providersTry.receipt': '消息已发送 · 已读取回应 · 本轮已结束 · {agent} {version} · {when}',
  'providersTry.today': '今天 {time}',
  'providersTry.fail.no_answer': '60 秒内没有回应。',
  'providersTry.fail.no_answer.next': '代理已连接但没有回应。请检查你套餐的上限，或重试。',
  'providersTry.fail.not_signed_in': '{agent} 未登录。',
  'providersTry.fail.error': '{agent} 回应了一个错误：“{text}”',
  'providersTry.fail.empty': '{agent} 发送了空回应。',
  'providersTry.fail.no_end': '{agent} 在本轮结束前停止了。',
  'providersTry.chip.none': '未测试',
  'providersTry.chip.today': '今天已回应',
  'providersTry.chip.days.one': '1 天前已回应',
  'providersTry.chip.days.other': '{n} 天前已回应',
  'providersTry.chip.version': '未在 {version} 上测试',
  'providersTry.chip.failed': '测试失败',
};

export const zhHant = {
  'providersTry.title': '測試',
  'providersTry.sends': '在空白資料夾中傳送一則簡短的測試訊息，並等待只含一個詞「ready」的回覆。',
  'providersTry.costs': '這會用掉一點你的 {agent} 額度。代理要求的任何權限都會被拒絕。',
  'providersTry.send': '傳送測試訊息',
  'providersTry.again': '再傳送一次',
  'providersTry.waiting': '正在等 {agent} 回答…',
  'providersTry.cancel': '取消',
  'providersTry.answered': '{seconds} 秒內回答了「{text}」。',
  'providersTry.receipt': '訊息已傳送 · 已讀取回答 · 這一輪已結束 · {agent} {version} · {when}',
  'providersTry.today': '今天 {time}',
  'providersTry.fail.no_answer': '60 秒內沒有回答。',
  'providersTry.fail.no_answer.next': '代理已連線但沒有回答。請檢查你方案的上限，或再試一次。',
  'providersTry.fail.not_signed_in': '{agent} 尚未登入。',
  'providersTry.fail.error': '{agent} 回覆了錯誤：「{text}」',
  'providersTry.fail.empty': '{agent} 傳回空白的回答。',
  'providersTry.fail.no_end': '{agent} 在這一輪結束前就停止了。',
  'providersTry.chip.none': '未測試',
  'providersTry.chip.today': '今天已回答',
  'providersTry.chip.days.one': '1 天前已回答',
  'providersTry.chip.days.other': '{n} 天前已回答',
  'providersTry.chip.version': '未在 {version} 上測試',
  'providersTry.chip.failed': '測試失敗',
};

export const es = {
  'providersTry.title': 'Prueba',
  'providersTry.sends': 'Envía un breve mensaje de prueba en una carpeta vacía y espera la respuesta de una sola palabra “ready”.',
  'providersTry.costs': 'Usa un poco de tu cuota de {agent}. Se rechaza cualquier permiso que pida el agente.',
  'providersTry.send': 'Enviar un mensaje de prueba',
  'providersTry.again': 'Volver a enviar',
  'providersTry.waiting': 'Esperando a que {agent} responda…',
  'providersTry.cancel': 'Cancelar',
  'providersTry.answered': 'Respondió “{text}” en {seconds} s.',
  'providersTry.receipt': 'Mensaje enviado · respuesta leída · turno terminado · {agent} {version} · {when}',
  'providersTry.today': 'hoy {time}',
  'providersTry.fail.no_answer': 'Sin respuesta en 60 segundos.',
  'providersTry.fail.no_answer.next': 'El agente se conectó pero no respondió. Revisa el límite de tu plan o vuelve a intentarlo.',
  'providersTry.fail.not_signed_in': '{agent} no tiene la sesión iniciada.',
  'providersTry.fail.error': '{agent} respondió con un error: “{text}”',
  'providersTry.fail.empty': '{agent} envió una respuesta vacía.',
  'providersTry.fail.no_end': '{agent} se detuvo antes de que terminara el turno.',
  'providersTry.chip.none': 'Sin probar',
  'providersTry.chip.today': 'Respondió hoy',
  'providersTry.chip.days.one': 'Respondió hace 1 día',
  'providersTry.chip.days.other': 'Respondió hace {n} días',
  'providersTry.chip.version': 'Sin probar en {version}',
  'providersTry.chip.failed': 'La prueba falló',
};

export const fr = {
  'providersTry.title': 'Tester',
  'providersTry.sends': 'Envoie un court message de test dans un dossier vide et attend la réponse en un seul mot « ready ».',
  'providersTry.costs': 'Cela utilise un peu de votre quota {agent}. Tout ce pour quoi l’agent demande une autorisation est refusé.',
  'providersTry.send': 'Envoyer un message de test',
  'providersTry.again': 'Renvoyer',
  'providersTry.waiting': 'En attente de la réponse de {agent}…',
  'providersTry.cancel': 'Annuler',
  'providersTry.answered': 'A répondu « {text} » en {seconds} s.',
  'providersTry.receipt': 'Message envoyé · réponse lue · tour terminé · {agent} {version} · {when}',
  'providersTry.today': 'aujourd’hui {time}',
  'providersTry.fail.no_answer': 'Pas de réponse en 60 secondes.',
  'providersTry.fail.no_answer.next': 'L’agent s’est connecté mais n’a pas répondu. Vérifiez la limite de votre forfait, ou réessayez.',
  'providersTry.fail.not_signed_in': '{agent} n’est pas connecté.',
  'providersTry.fail.error': '{agent} a répondu par une erreur : « {text} »',
  'providersTry.fail.empty': '{agent} a envoyé une réponse vide.',
  'providersTry.fail.no_end': '{agent} s’est arrêté avant la fin du tour.',
  'providersTry.chip.none': 'Pas testé',
  'providersTry.chip.today': 'A répondu aujourd’hui',
  'providersTry.chip.days.one': 'A répondu il y a 1 jour',
  'providersTry.chip.days.other': 'A répondu il y a {n} jours',
  'providersTry.chip.version': 'Pas testé sur {version}',
  'providersTry.chip.failed': 'Échec du test',
};

export const pt = {
  'providersTry.title': 'Testar',
  'providersTry.sends': 'Envia uma breve mensagem de teste em uma pasta vazia e espera a resposta de uma só palavra “ready”.',
  'providersTry.costs': 'Usa um pouco da sua cota do {agent}. Tudo o que o agente pedir permissão para fazer é recusado.',
  'providersTry.send': 'Enviar uma mensagem de teste',
  'providersTry.again': 'Enviar novamente',
  'providersTry.waiting': 'Esperando o {agent} responder…',
  'providersTry.cancel': 'Cancelar',
  'providersTry.answered': 'Respondeu “{text}” em {seconds} s.',
  'providersTry.receipt': 'Mensagem enviada · resposta lida · turno encerrado · {agent} {version} · {when}',
  'providersTry.today': 'hoje {time}',
  'providersTry.fail.no_answer': 'Sem resposta em 60 segundos.',
  'providersTry.fail.no_answer.next': 'O agente conectou, mas não respondeu. Verifique o limite do seu plano ou tente de novo.',
  'providersTry.fail.not_signed_in': '{agent} está sem login.',
  'providersTry.fail.error': '{agent} respondeu com um erro: “{text}”',
  'providersTry.fail.empty': '{agent} enviou uma resposta vazia.',
  'providersTry.fail.no_end': '{agent} parou antes de o turno terminar.',
  'providersTry.chip.none': 'Não testado',
  'providersTry.chip.today': 'Respondeu hoje',
  'providersTry.chip.days.one': 'Respondeu há 1 dia',
  'providersTry.chip.days.other': 'Respondeu há {n} dias',
  'providersTry.chip.version': 'Não testado na {version}',
  'providersTry.chip.failed': 'Teste falhou',
};
