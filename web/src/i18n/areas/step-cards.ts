// Witnessed Step, Lease and pay hand-off cards (decisions/StepCard.tsx), the "after reading" line every owner card
// shows (decisions/DecisionsWidget.tsx), and the plain lines of their refused answers (errors.tsx).
declare module '../index' {
  interface AreaKeys {
    'step.preview': true;
    'step.err.guide': true;
    'step.title': true;
    'step.click': true;
    'step.press': true;
    'step.seen': true;
    'step.handsSeen': true;
    'step.page': true;
    'step.app': true;
    'step.fields': true;
    'step.fieldsHands': true;
    'step.field.window': true;
    'step.field.control': true;
    'step.field.option': true;
    'step.field.menu': true;
    'step.field.value': true;
    'step.shotAlt': true;
    'step.shotMissing': true;
    'step.botSays': true;
    'step.expires': true;
    'step.expired': true;
    'step.hold': true;
    'step.holding': true;
    'step.holdHint': true;
    'step.handsHoldHint': true;
    'step.no': true;
    'lease.title': true;
    'lease.yes': true;
    'lease.no': true;
    'handoff.title': true;
    'handoff.why': true;
    'handoff.handsWhy': true;
    'handoff.link': true;
    'handoff.noYes': true;
    'handoff.close': true;
    'card.afterReading': true;
    'card.source.tool': true;
    'card.source.web': true;
    'card.source.mail': true;
    'step.err.payNoYes': true;
    'step.err.answer': true;
    'step.err.noPicture': true;
    'step.err.noText': true;
    'step.err.stale': true;
    'step.err.handsAppNotAllowed': true;
    'step.err.handsAppDenied': true;
    'step.err.handsStopped': true;
    'step.err.handsLeaseGone': true;
    'step.err.handsStopUnsaved': true;
    'step.err.handsBusy': true;
    'step.err.handsSuperseded': true;
    'step.err.handsNotStarted': true;
    'step.err.handsLockStays': true;
    'step.err.vaultKeychain': true;
    'step.err.vaultUnsigned': true;
    'step.err.vaultTouch': true;
    'step.err.vaultItem': true;
    'step.err.vaultStuck': true;
    'step.err.vaultDamaged': true;
    'step.err.vaultUnsure': true;
    'step.err.vaultNoCard': true;
    'step.err.codeUsed': true;
    'step.err.codeByHand': true;
    'step.err.vaultSheet': true;
    'step.err.fillByHand': true;
    'step.err.vaultList': true;
    'step.err.vaultWindow': true;
    'step.err.handsConfirm': true;
    'step.err.handsUnavailable': true;
    'step.err.handsLimit': true;
    'step.err.handsKeychain': true;
    'step.err.handsSave': true;
    'step.err.handsGone': true;
    'step.err.handsBotMayNot': true;
  }
}

export const en = {
  'step.title': 'Step · {action}',
  'step.click': 'click “{label}”',
  'step.press': 'press {key} on “{label}”',
  'step.seen': 'What the app saw on the page',
  'step.handsSeen': 'What Nunchiro Hands saw in the app',
  'step.page': 'Page: {url}',
  'step.app': 'App: {app}',
  'step.fields': 'Fields on the page',
  'step.fieldsHands': 'Fields in this window',
  'step.field.window': 'Window',
  'step.field.control': 'Control',
  'step.field.option': 'Option',
  'step.field.menu': 'Menu',
  'step.field.value': 'Value',
  'step.shotAlt': 'The control on the page, as the app pictured it',
  'step.shotMissing': 'The picture could not be read.',
  'step.botSays': 'The bot says: {note}',
  'step.expires': 'Counts as No in {minutes} min',
  'step.expired': 'Counts as No now',
  'step.hold': 'Hold to allow once',
  'step.holding': 'Keep holding…',
  'step.holdHint': 'Runs once, only while the page is unchanged. It cannot be undone.',
  'step.handsHoldHint': 'Runs once, only while the app UI is unchanged. It cannot be undone.',
  'step.no': 'Do not press',
  'lease.title': 'Lease · {host}',
  'lease.yes': 'Allow for 30 minutes',
  'lease.no': 'Not now',
  'handoff.title': 'Pay by hand · {host}',
  'handoff.why': 'The bot reached “{label}”, which can move money, and pressed nothing. Take control of the page in the browser pane and pay yourself.',
  'handoff.handsWhy': 'The bot reached “{label}” in {app}, which can move money, and pressed nothing. Handle payment yourself in the app.',
  'handoff.link': 'Open the page in this device’s browser',
  'handoff.noYes': 'Nunchiro never pays for you: there is no Yes here.',
  'handoff.close': 'Close',
  'card.afterReading': 'after reading: {source}',
  'card.source.tool': 'a tool',
  'card.source.web': 'web',
  'card.source.mail': 'mail',
  'step.err.payNoYes': 'Nunchiro never pays for you, so this card has no Yes. Pay by hand on the page, then close the card.',
  'step.err.answer': 'This card takes only its own Yes or No.',
  'step.err.noPicture': 'The picture of this step is no longer kept.',
  'step.err.noText': 'This card’s No takes no words. Press its No, then tell the bot in its chat.',
  'step.err.stale': 'The page changed after the Yes, so nothing was pressed.',
  'step.err.handsAppNotAllowed': 'This Mac app is no longer allowed in Nunchiro Hands, so nothing was granted.',
  'step.preview': 'Show on screen',
  'step.err.guide': 'Hands can’t point to this control. Check that the window is visible and the card is still open.',
  'step.err.handsAppDenied': 'Nunchiro Hands refused this action right now; check that the kill-switch and lease are active.',
  'step.err.handsStopped': 'You stopped Nunchiro Hands, so nothing ran. Press Resume Hands in the Hands panel on this Mac to use it again.',
  'step.err.handsLeaseGone': 'This work had already ended, so nothing was stopped. Look at the list again.',
  'step.err.handsStopUnsaved': 'Nunchiro Hands stopped on this Mac, but the stop could not be saved to disk. Every chat stays stopped for now. Check again after restarting Nunchiro.',
  'step.err.handsBusy': '{chat} is using {app} now. This card stays here. Answer it again when that chat is done.',
  'step.err.handsSuperseded': 'The agent has moved on since this card was made, so nothing was pressed.',
  'step.err.handsNotStarted': 'The action could not start, so nothing was pressed. The agent has to ask again.',
  'step.err.handsLockStays': 'The sign-in lock could not be cleared, so agents still cannot see or use the app. Check that the disk has free space, then try again.',
  'step.err.vaultKeychain': 'Your login keychain is locked. Unlock it in Keychain Access, then try again.',
  'step.err.vaultUnsigned': 'This build of Nunchiro Hands is not signed, so it cannot use saved sign-ins.',
  'step.err.vaultTouch': 'Nobody confirmed it with Touch ID or the Mac password, so nothing happened. Try again.',
  'step.err.vaultItem': 'This sign-in is gone, or it is for another app or address. Pick another one.',
  'step.err.vaultStuck': 'The keychain did not delete every sign-in. Try again.',
  'step.err.vaultDamaged': 'A saved sign-in is damaged or was changed by another program, so Nunchiro uses none of them. Delete all of them in Settings > Permissions & Approvals, then add them again.',
  'step.err.vaultUnsure': 'Nunchiro Hands did not say whether this was deleted. Look at the list before you try again.',
  'step.err.vaultNoCard': 'No open card asks for a sign-in in this app any more, so nothing opened.',
  'step.err.codeUsed': 'The code of this moment was used already. Try again in a few seconds.',
  'step.err.codeByHand': 'Nunchiro shows a code only while you have control of the app. Press “I’ll do it” first.',
  'step.err.vaultSheet': 'The window for the password did not open. Try again.',
  'step.err.fillByHand': 'Nunchiro does not fill a password here. Sign in by hand in the app.',
  'step.err.vaultList': 'Nunchiro Hands could not read the saved sign-ins. Try again.',
  'step.err.vaultWindow': 'Saved sign-ins work only in the Nunchiro window on this Mac, and not in a Nunchiro that an agent started.',
  'step.err.handsConfirm': 'Open Mac apps in Settings and review the current settings before confirming them.',
  'step.err.handsUnavailable': 'This build cannot save Mac app settings securely. Every app stays at Careful.',
  'step.err.handsLimit': 'Remove some Mac app settings before adding more.',
  'step.err.handsKeychain': 'Mac app settings could not be saved. Unlock your login keychain or restart Nunchiro after an update and try again.',
  'step.err.handsSave': 'Mac app settings could not be saved. Check that the disk is writable and reopen Mac apps in Settings.',
  'step.err.handsGone': 'That app or bot is no longer there, so nothing changed.',
  'step.err.handsBotMayNot': 'This bot may not use Mac apps, so nothing changed.',
};

export const ko = {
  'step.title': '단계 · {action}',
  'step.click': '“{label}” 클릭',
  'step.press': '“{label}”에서 {key} 누르기',
  'step.seen': '앱이 페이지에서 본 내용',
  'step.handsSeen': 'Nunchiro Hands가 앱에서 본 내용',
  'step.page': '페이지: {url}',
  'step.app': '앱: {app}',
  'step.fields': '페이지의 입력란',
  'step.fieldsHands': '이 창의 입력란',
  'step.field.window': '창',
  'step.field.control': '컨트롤',
  'step.field.option': '옵션',
  'step.field.menu': '메뉴',
  'step.field.value': '값',
  'step.shotAlt': '앱이 찍은 페이지의 컨트롤',
  'step.shotMissing': '그림을 읽을 수 없습니다.',
  'step.botSays': '봇의 말: {note}',
  'step.expires': '{minutes}분 뒤 거절로 처리',
  'step.expired': '지금 거절로 처리',
  'step.hold': '길게 눌러 한 번 허용',
  'step.holding': '계속 누르세요…',
  'step.holdHint': '페이지가 그대로일 때 한 번만 실행됩니다. 되돌릴 수 없습니다.',
  'step.handsHoldHint': '앱 화면이 그대로일 때 한 번만 실행됩니다. 되돌릴 수 없습니다.',
  'step.no': '누르지 않기',
  'lease.title': '임시 허가 · {host}',
  'lease.yes': '30분 동안 허용',
  'lease.no': '나중에',
  'handoff.title': '직접 결제 · {host}',
  'handoff.why': '봇이 돈이 나갈 수 있는 “{label}”에 이르렀고 아무것도 누르지 않았습니다. 브라우저 패널에서 제어 가져오기로 페이지를 받아 직접 결제하세요.',
  'handoff.handsWhy': '봇이 {app}에서 돈이 나갈 수 있는 “{label}”에 이르렀고 아무것도 누르지 않았습니다. 앱에서 직접 결제하세요.',
  'handoff.link': '이 기기의 브라우저에서 페이지 열기',
  'handoff.noYes': 'Nunchiro는 대신 결제하지 않습니다. 여기에는 허용이 없습니다.',
  'handoff.close': '닫기',
  'card.afterReading': '읽은 뒤: {source}',
  'card.source.tool': '도구',
  'card.source.web': '웹',
  'card.source.mail': '메일',
  'step.err.payNoYes': 'Nunchiro는 대신 결제하지 않으므로 이 카드에는 허용이 없습니다. 페이지에서 직접 결제한 뒤 카드를 닫으세요.',
  'step.err.answer': '이 카드는 자체 허용 또는 거절만 받습니다.',
  'step.err.noPicture': '이 단계의 그림이 더 이상 남아 있지 않습니다.',
  'step.err.noText': '이 카드의 거절에는 글을 붙일 수 없습니다. 거절을 누른 뒤 봇의 채팅에서 알리세요.',
  'step.err.stale': '허용한 뒤 페이지가 바뀌어 아무것도 누르지 않았습니다.',
  'step.err.handsAppNotAllowed': '이 Mac 앱은 더 이상 Nunchiro Hands에서 허용되지 않아 승인하지 않았습니다.',
  'step.err.handsAppDenied': '지금은 Nunchiro Hands가 이 동작을 거절했습니다. 비상 중지 단축키와 임시 허가 상태를 확인하세요.',
};

export const ja = {
  'step.title': 'ステップ · {action}',
  'step.click': '「{label}」をクリック',
  'step.press': '「{label}」で {key} を押す',
  'step.seen': 'アプリがページで見た内容',
  'step.handsSeen': 'Nunchiro Hands がアプリで確認した内容',
  'step.page': 'ページ：{url}',
  'step.app': 'アプリ：{app}',
  'step.fields': 'ページの入力欄',
  'step.fieldsHands': 'このウィンドウの項目',
  'step.field.window': 'ウィンドウ',
  'step.field.control': 'コントロール',
  'step.field.option': '選択肢',
  'step.field.menu': 'メニュー',
  'step.field.value': '値',
  'step.shotAlt': 'アプリが撮影したページ上のコントロール',
  'step.shotMissing': '画像を読み込めませんでした。',
  'step.botSays': 'ボットの説明：{note}',
  'step.expires': 'あと {minutes} 分で「いいえ」扱い',
  'step.expired': '「いいえ」扱いになりました',
  'step.hold': '長押しで 1 回だけ許可',
  'step.holding': 'そのまま押し続けてください…',
  'step.holdHint': 'ページが変わっていない間に 1 回だけ実行します。元に戻せません。',
  'step.handsHoldHint': 'アプリ画面が変わっていない間に 1 回だけ実行します。元に戻せません。',
  'step.no': '押さない',
  'lease.title': '一時許可 · {host}',
  'lease.yes': '30 分間許可',
  'lease.no': '今はしない',
  'handoff.title': '手動で支払う · {host}',
  'handoff.why': 'ボットはお金が動く可能性のある「{label}」に到達し、何も押していません。ブラウザのペインで操作を引き継ぎ、ご自身で支払ってください。',
  'handoff.handsWhy': 'ボットは {app} でお金が動く可能性のある「{label}」に到達し、何も押していません。アプリでご自身で支払ってください。',
  'handoff.link': 'このデバイスのブラウザでページを開く',
  'handoff.noYes': 'Nunchiro が代わりに支払うことはありません。ここに「はい」はありません。',
  'handoff.close': '閉じる',
  'card.afterReading': '読んだ後：{source}',
  'card.source.tool': 'ツール',
  'card.source.web': 'ウェブ',
  'card.source.mail': 'メール',
  'step.err.payNoYes': 'Nunchiro が代わりに支払うことはないため、このカードに「はい」はありません。ページで手動で支払ってから、カードを閉じてください。',
  'step.err.answer': 'このカードが受け付けるのは、カード自身の「はい」か「いいえ」だけです。',
  'step.err.noPicture': 'このステップの画像はもう保存されていません。',
  'step.err.noText': 'このカードの「いいえ」には文章を付けられません。「いいえ」を押してから、ボットのチャットで伝えてください。',
  'step.err.stale': '「はい」の後にページが変わったため、何も押していません。',
  'step.err.handsAppNotAllowed': 'この Mac アプリは Nunchiro Hands で許可されなくなったため、承認されませんでした。',
  'step.err.handsAppDenied': '現在 Nunchiro Hands がこの操作を拒否しました。緊急停止キーと一時許可を確認してください。',
};

export const zhHans = {
  'step.title': '步骤 · {action}',
  'step.click': '点击“{label}”',
  'step.press': '在“{label}”上按 {key}',
  'step.seen': '应用在页面上看到的内容',
  'step.handsSeen': 'Nunchiro Hands 在应用中看到的内容',
  'step.page': '页面：{url}',
  'step.app': '应用：{app}',
  'step.fields': '页面上的字段',
  'step.fieldsHands': '此窗口中的字段',
  'step.field.window': '窗口',
  'step.field.control': '控件',
  'step.field.option': '选项',
  'step.field.menu': '菜单',
  'step.field.value': '值',
  'step.shotAlt': '应用拍下的页面控件',
  'step.shotMissing': '无法读取图片。',
  'step.botSays': '机器人说：{note}',
  'step.expires': '{minutes} 分钟后视为拒绝',
  'step.expired': '现在视为拒绝',
  'step.hold': '按住以允许一次',
  'step.holding': '继续按住…',
  'step.holdHint': '仅在页面未变时运行一次，且无法撤销。',
  'step.handsHoldHint': '仅在应用界面未变时运行一次，且无法撤销。',
  'step.no': '不要按',
  'lease.title': '临时许可 · {host}',
  'lease.yes': '允许 30 分钟',
  'lease.no': '以后',
  'handoff.title': '手动付款 · {host}',
  'handoff.why': '机器人到达了可能动用资金的“{label}”，没有按下任何内容。请在浏览器面板中接管控制并自行付款。',
  'handoff.handsWhy': '机器人在 {app} 中到达了可能动用资金的“{label}”，没有按下任何内容。请在应用中自行付款。',
  'handoff.link': '在此设备的浏览器中打开页面',
  'handoff.noYes': 'Nunchiro 从不替你付款：这里没有“允许”。',
  'handoff.close': '关闭',
  'card.afterReading': '读取后：{source}',
  'card.source.tool': '工具',
  'card.source.web': '网页',
  'card.source.mail': '邮件',
  'step.err.payNoYes': 'Nunchiro 从不替你付款，所以此卡片没有“允许”。请在页面上手动付款，然后关闭卡片。',
  'step.err.answer': '此卡片只接受它自己的允许或拒绝。',
  'step.err.noPicture': '此步骤的图片已不再保留。',
  'step.err.noText': '此卡片的拒绝不能附带文字。请按拒绝，然后在机器人的聊天中告诉它。',
  'step.err.stale': '允许之后页面已变化，因此没有按下任何内容。',
  'step.err.handsAppNotAllowed': '此 Mac 应用已不再受 Nunchiro Hands 允许，因此未予批准。',
  'step.err.handsAppDenied': 'Nunchiro Hands 当前拒绝了此操作，请检查紧急停止开关与临时许可状态。',
};

export const zhHant = {
  'step.title': '步驟 · {action}',
  'step.click': '點擊「{label}」',
  'step.press': '在「{label}」上按 {key}',
  'step.seen': '應用程式在頁面上看到的內容',
  'step.handsSeen': 'Nunchiro Hands 在應用程式中看到的內容',
  'step.page': '頁面：{url}',
  'step.app': '應用程式：{app}',
  'step.fields': '頁面上的欄位',
  'step.fieldsHands': '此視窗中的欄位',
  'step.field.window': '視窗',
  'step.field.control': '控制項',
  'step.field.option': '選項',
  'step.field.menu': '選單',
  'step.field.value': '值',
  'step.shotAlt': '應用程式拍下的頁面控制項',
  'step.shotMissing': '無法讀取圖片。',
  'step.botSays': '機器人說：{note}',
  'step.expires': '{minutes} 分鐘後視為拒絕',
  'step.expired': '現在視為拒絕',
  'step.hold': '按住以允許一次',
  'step.holding': '繼續按住…',
  'step.holdHint': '僅在頁面未變時執行一次，且無法復原。',
  'step.handsHoldHint': '僅在應用程式介面未變時執行一次，且無法復原。',
  'step.no': '不要按',
  'lease.title': '臨時許可 · {host}',
  'lease.yes': '允許 30 分鐘',
  'lease.no': '以後',
  'handoff.title': '手動付款 · {host}',
  'handoff.why': '機器人到達了可能動用資金的「{label}」，沒有按下任何內容。請在瀏覽器面板中接管控制並自行付款。',
  'handoff.handsWhy': '機器人在 {app} 中到達了可能動用資金的「{label}」，沒有按下任何內容。請在應用程式中自行付款。',
  'handoff.link': '在此裝置的瀏覽器中開啟頁面',
  'handoff.noYes': 'Nunchiro 從不替你付款：這裡沒有「允許」。',
  'handoff.close': '關閉',
  'card.afterReading': '讀取後：{source}',
  'card.source.tool': '工具',
  'card.source.web': '網頁',
  'card.source.mail': '郵件',
  'step.err.payNoYes': 'Nunchiro 從不替你付款，所以此卡片沒有「允許」。請在頁面上手動付款，然後關閉卡片。',
  'step.err.answer': '此卡片只接受它自己的允許或拒絕。',
  'step.err.noPicture': '此步驟的圖片已不再保留。',
  'step.err.noText': '此卡片的拒絕不能附帶文字。請按拒絕，然後在機器人的聊天中告訴它。',
  'step.err.stale': '允許之後頁面已變化，因此沒有按下任何內容。',
  'step.err.handsAppNotAllowed': '此 Mac 應用程式已不再受 Nunchiro Hands 允許，因此未予核准。',
  'step.err.handsAppDenied': 'Nunchiro Hands 目前拒絕了此操作，請檢查緊急停止開關與臨時許可狀態。',
};

export const es = {
  'step.title': 'Paso · {action}',
  'step.click': 'hacer clic en “{label}”',
  'step.press': 'pulsar {key} en “{label}”',
  'step.seen': 'Lo que la app vio en la página',
  'step.handsSeen': 'Lo que Nunchiro Hands vio en la app',
  'step.page': 'Página: {url}',
  'step.app': 'App: {app}',
  'step.fields': 'Campos de la página',
  'step.fieldsHands': 'Campos de esta ventana',
  'step.field.window': 'Ventana',
  'step.field.control': 'Control',
  'step.field.option': 'Opción',
  'step.field.menu': 'Menú',
  'step.field.value': 'Valor',
  'step.shotAlt': 'El control en la página, tal como lo captó la app',
  'step.shotMissing': 'No se pudo leer la imagen.',
  'step.botSays': 'El bot dice: {note}',
  'step.expires': 'Cuenta como No en {minutes} min',
  'step.expired': 'Ya cuenta como No',
  'step.hold': 'Mantén pulsado para permitir una vez',
  'step.holding': 'Sigue pulsando…',
  'step.holdHint': 'Se ejecuta una vez, solo si la página sigue igual. No se puede deshacer.',
  'step.handsHoldHint': 'Se ejecuta una vez, solo si la interfaz de la app sigue igual. No se puede deshacer.',
  'step.no': 'No pulsar',
  'lease.title': 'Permiso temporal · {host}',
  'lease.yes': 'Permitir 30 minutos',
  'lease.no': 'Ahora no',
  'handoff.title': 'Pagar a mano · {host}',
  'handoff.why': 'El bot llegó a “{label}”, que puede mover dinero, y no pulsó nada. Toma el control de la página en el panel del navegador y paga tú.',
  'handoff.handsWhy': 'El bot llegó a “{label}” en {app}, que puede mover dinero, y no pulsó nada. Haz el pago tú mismo en la app.',
  'handoff.link': 'Abrir la página en el navegador de este dispositivo',
  'handoff.noYes': 'Nunchiro nunca paga por ti: aquí no hay Sí.',
  'handoff.close': 'Cerrar',
  'card.afterReading': 'después de leer: {source}',
  'card.source.tool': 'una herramienta',
  'card.source.web': 'la web',
  'card.source.mail': 'el correo',
  'step.err.payNoYes': 'Nunchiro nunca paga por ti, así que esta tarjeta no tiene Sí. Paga a mano en la página y luego cierra la tarjeta.',
  'step.err.answer': 'Esta tarjeta solo acepta su propio Sí o No.',
  'step.err.noPicture': 'La imagen de este paso ya no se guarda.',
  'step.err.noText': 'El No de esta tarjeta no lleva texto. Pulsa su No y luego díselo al bot en su chat.',
  'step.err.stale': 'La página cambió después del Sí, así que no se pulsó nada.',
  'step.err.handsAppNotAllowed': 'Esta app de Mac ya no está permitida en Nunchiro Hands, así que no se concedió nada.',
  'step.err.handsAppDenied': 'Nunchiro Hands rechazó esta acción en este momento; comprueba el interruptor de parada y el permiso temporal.',
};

export const fr = {
  'step.title': 'Étape · {action}',
  'step.click': 'cliquer sur « {label} »',
  'step.press': 'appuyer sur {key} sur « {label} »',
  'step.seen': 'Ce que l’app a vu sur la page',
  'step.handsSeen': 'Ce que Nunchiro Hands a vu dans l’app',
  'step.page': 'Page : {url}',
  'step.app': 'App : {app}',
  'step.fields': 'Champs de la page',
  'step.fieldsHands': 'Champs de cette fenêtre',
  'step.field.window': 'Fenêtre',
  'step.field.control': 'Contrôle',
  'step.field.option': 'Option',
  'step.field.menu': 'Menu',
  'step.field.value': 'Valeur',
  'step.shotAlt': 'Le contrôle sur la page, tel que l’app l’a capturé',
  'step.shotMissing': 'L’image n’a pas pu être lue.',
  'step.botSays': 'Le bot dit : {note}',
  'step.expires': 'Vaut Non dans {minutes} min',
  'step.expired': 'Vaut Non maintenant',
  'step.hold': 'Maintenir pour autoriser une fois',
  'step.holding': 'Continuez d’appuyer…',
  'step.holdHint': 'S’exécute une fois, seulement si la page n’a pas changé. Irréversible.',
  'step.handsHoldHint': 'S’exécute une fois, seulement si l’interface de l’app n’a pas changé. Irréversible.',
  'step.no': 'Ne pas appuyer',
  'lease.title': 'Autorisation temporaire · {host}',
  'lease.yes': 'Autoriser 30 minutes',
  'lease.no': 'Pas maintenant',
  'handoff.title': 'Payer à la main · {host}',
  'handoff.why': 'Le bot a atteint « {label} », qui peut déplacer de l’argent, et n’a rien pressé. Prenez le contrôle de la page dans le volet du navigateur et payez vous-même.',
  'handoff.handsWhy': 'Le bot a atteint « {label} » dans {app}, qui peut déplacer de l’argent, et n’a rien pressé. Effectuez le paiement vous-même dans l’app.',
  'handoff.link': 'Ouvrir la page dans le navigateur de cet appareil',
  'handoff.noYes': 'Nunchiro ne paie jamais à votre place : il n’y a pas de Oui ici.',
  'handoff.close': 'Fermer',
  'card.afterReading': 'après lecture : {source}',
  'card.source.tool': 'un outil',
  'card.source.web': 'le web',
  'card.source.mail': 'le courrier',
  'step.err.payNoYes': 'Nunchiro ne paie jamais à votre place, donc cette carte n’a pas de Oui. Payez à la main sur la page, puis fermez la carte.',
  'step.err.answer': 'Cette carte n’accepte que son propre Oui ou Non.',
  'step.err.noPicture': 'L’image de cette étape n’est plus conservée.',
  'step.err.noText': 'Le Non de cette carte ne prend pas de texte. Appuyez sur son Non, puis dites-le au bot dans sa conversation.',
  'step.err.stale': 'La page a changé après le Oui, donc rien n’a été pressé.',
  'step.err.handsAppNotAllowed': 'Cette app Mac n’est plus autorisée dans Nunchiro Hands, donc rien n’a été accordé.',
  'step.err.handsAppDenied': 'Nunchiro Hands a refusé cette action pour le moment ; vérifiez l’arrêt d’urgence et l’autorisation temporaire.',
};

export const pt = {
  'step.title': 'Etapa · {action}',
  'step.click': 'clicar em “{label}”',
  'step.press': 'pressionar {key} em “{label}”',
  'step.seen': 'O que o app viu na página',
  'step.handsSeen': 'O que o Nunchiro Hands viu no app',
  'step.page': 'Página: {url}',
  'step.app': 'App: {app}',
  'step.fields': 'Campos da página',
  'step.fieldsHands': 'Campos nesta janela',
  'step.field.window': 'Janela',
  'step.field.control': 'Controle',
  'step.field.option': 'Opção',
  'step.field.menu': 'Menu',
  'step.field.value': 'Valor',
  'step.shotAlt': 'O controle na página, como o app o capturou',
  'step.shotMissing': 'Não foi possível ler a imagem.',
  'step.botSays': 'O bot diz: {note}',
  'step.expires': 'Conta como Não em {minutes} min',
  'step.expired': 'Já conta como Não',
  'step.hold': 'Mantenha pressionado para permitir uma vez',
  'step.holding': 'Continue pressionando…',
  'step.holdHint': 'Executa uma vez, só enquanto a página não mudar. Não pode ser desfeito.',
  'step.handsHoldHint': 'Executa uma vez, só enquanto a interface do app não mudar. Não pode ser desfeito.',
  'step.no': 'Não pressionar',
  'lease.title': 'Permissão temporária · {host}',
  'lease.yes': 'Permitir por 30 minutos',
  'lease.no': 'Agora não',
  'handoff.title': 'Pagar manualmente · {host}',
  'handoff.why': 'O bot chegou a “{label}”, que pode movimentar dinheiro, e não pressionou nada. Assuma o controle da página no painel do navegador e pague você mesmo.',
  'handoff.handsWhy': 'O bot chegou a “{label}” em {app}, que pode movimentar dinheiro, e não pressionou nada. Faça o pagamento você mesmo no app.',
  'handoff.link': 'Abrir a página no navegador deste dispositivo',
  'handoff.noYes': 'O Nunchiro nunca paga por você: não há Sim aqui.',
  'handoff.close': 'Fechar',
  'card.afterReading': 'após ler: {source}',
  'card.source.tool': 'uma ferramenta',
  'card.source.web': 'a web',
  'card.source.mail': 'o e-mail',
  'step.err.payNoYes': 'O Nunchiro nunca paga por você, então este cartão não tem Sim. Pague manualmente na página e depois feche o cartão.',
  'step.err.answer': 'Este cartão aceita apenas o próprio Sim ou Não.',
  'step.err.noPicture': 'A imagem desta etapa não está mais guardada.',
  'step.err.noText': 'O Não deste cartão não aceita texto. Pressione o Não e depois diga ao bot na conversa dele.',
  'step.err.stale': 'A página mudou depois do Sim, então nada foi pressionado.',
  'step.err.handsAppNotAllowed': 'Este app do Mac não é mais permitido no Nunchiro Hands, então nada foi concedido.',
  'step.err.handsAppDenied': 'O Nunchiro Hands recusou esta ação agora; verifique o atalho de parada e a permissão temporária.',
};
