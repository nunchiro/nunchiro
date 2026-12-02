// Ticket 358, mock #acplogin: an ACP agent's sign-in row in Settings > Accounts.
declare module '../index' {
  interface AreaKeys {
    'acpLogin.signIn': true;
    'acpLogin.agent': true;
    'acpLogin.terminal': true;
    'acpLogin.method': true;
    'acpLogin.waiting': true;
    'acpLogin.signing': true;
    'acpLogin.signed': true;
    'acpLogin.failed': true;
    'acpLogin.timedOut': true;
    'acpLogin.badLink': true;
    'acpLogin.checkFailed': true;
    'acpLogin.google': true;
    'acpLogin.open': true;
    'acpLogin.waitingGoogle': true;
    'acpLogin.paste': true;
    'acpLogin.send': true;
    'acpLogin.badPaste': true;
    'acpLogin.pasteRejected': true;
  }
}

export const en = {
  'acpLogin.signIn': 'Sign in',
  'acpLogin.agent': 'Agent login',
  'acpLogin.terminal': 'Terminal',
  'acpLogin.method': 'Sign-in method',
  'acpLogin.waiting': 'Waiting for the sign-in window the agent opened.',
  'acpLogin.signing': 'Signing in',
  'acpLogin.signed': 'Signed in',
  'acpLogin.failed': 'The sign-in did not finish.',
  'acpLogin.timedOut': 'The sign-in timed out.',
  'acpLogin.checkFailed': 'Could not read the sign-in state. Open this row again to retry.',
  'acpLogin.badLink': 'The agent sent a sign-in link that Nunchiro cannot open.',
  'acpLogin.google': 'Google account',
  'acpLogin.open': 'Open in browser',
  'acpLogin.waitingGoogle': 'Sign in with Google in your browser. If you signed in on another device, paste the address that its browser ended on (it starts with http://127.0.0.1) and press Send.',
  'acpLogin.paste': 'Redirect URL',
  'acpLogin.send': 'Send',
  'acpLogin.badPaste': 'That is not the redirect URL of this sign-in. Copy the whole address from the browser\'s address bar after you sign in.',
  'acpLogin.pasteRejected': 'The agent did not accept that redirect URL. Start the sign-in again.',
};

export const ko = {
  'acpLogin.signIn': '로그인',
  'acpLogin.agent': '에이전트 로그인',
  'acpLogin.terminal': '터미널',
  'acpLogin.method': '로그인 방법',
  'acpLogin.waiting': '에이전트가 연 로그인 창을 기다리는 중입니다.',
  'acpLogin.signing': '로그인 중',
  'acpLogin.signed': '로그인됨',
  'acpLogin.failed': '로그인이 끝나지 않았습니다.',
  'acpLogin.timedOut': '로그인 시간이 초과되었습니다.',
  'acpLogin.checkFailed': '로그인 상태를 읽지 못했습니다. 이 행을 다시 열어 확인하세요.',
  'acpLogin.badLink': '에이전트가 보낸 로그인 링크를 Nunchiro가 열 수 없습니다.',
  'acpLogin.google': 'Google 계정',
  'acpLogin.open': '브라우저에서 열기',
  'acpLogin.waitingGoogle': '브라우저에서 Google로 로그인하세요. 다른 기기에서 로그인했다면 그 기기의 브라우저가 마지막에 이동한 주소(http://127.0.0.1로 시작)를 붙여넣고 보내기를 누르세요.',
  'acpLogin.paste': '리디렉션 URL',
  'acpLogin.send': '보내기',
  'acpLogin.badPaste': '이 로그인의 리디렉션 URL이 아닙니다. 로그인한 뒤 브라우저 주소창의 주소를 통째로 복사하세요.',
  'acpLogin.pasteRejected': '에이전트가 그 리디렉션 URL을 받아들이지 않았습니다. 로그인을 다시 시작하세요.',
};

export const ja = {
  'acpLogin.signIn': 'ログイン',
  'acpLogin.agent': 'エージェントログイン',
  'acpLogin.terminal': 'ターミナル',
  'acpLogin.method': 'ログイン方法',
  'acpLogin.waiting': 'エージェントが開いたログイン画面を待っています。',
  'acpLogin.signing': 'ログイン中',
  'acpLogin.signed': 'ログイン済み',
  'acpLogin.failed': 'ログインは完了しませんでした。',
  'acpLogin.timedOut': 'ログインがタイムアウトしました。',
  'acpLogin.checkFailed': 'ログイン状態を読み取れませんでした。この行を開き直して再試行してください。',
  'acpLogin.badLink': 'エージェントが送ったログインリンクは Nunchiro では開けません。',
  'acpLogin.google': 'Google アカウント',
  'acpLogin.open': 'ブラウザで開く',
  'acpLogin.waitingGoogle': 'ブラウザで Google にログインしてください。別のデバイスでログインした場合は、そのブラウザが最後に開いたアドレス（http://127.0.0.1 で始まります）を貼り付けて「送信」を押してください。',
  'acpLogin.paste': 'リダイレクト URL',
  'acpLogin.send': '送信',
  'acpLogin.badPaste': 'これはこのログインのリダイレクト URL ではありません。ログインした後、ブラウザのアドレスバーにあるアドレス全体をコピーしてください。',
  'acpLogin.pasteRejected': 'エージェントがそのリダイレクト URL を受け付けませんでした。ログインをやり直してください。',
};

export const zhHans = {
  'acpLogin.signIn': '登录',
  'acpLogin.agent': '代理登录',
  'acpLogin.terminal': '终端',
  'acpLogin.method': '登录方式',
  'acpLogin.waiting': '正在等待代理打开的登录窗口。',
  'acpLogin.signing': '登录中',
  'acpLogin.signed': '已登录',
  'acpLogin.failed': '登录未完成。',
  'acpLogin.timedOut': '登录已超时。',
  'acpLogin.checkFailed': '无法读取登录状态。请重新打开此行再试。',
  'acpLogin.badLink': '代理发来的登录链接 Nunchiro 无法打开。',
  'acpLogin.google': 'Google 账户',
  'acpLogin.open': '在浏览器中打开',
  'acpLogin.waitingGoogle': '请在浏览器中使用 Google 登录。如果你在另一台设备上登录，请粘贴其浏览器最后停留的地址（以 http://127.0.0.1 开头），然后点击“发送”。',
  'acpLogin.paste': '重定向 URL',
  'acpLogin.send': '发送',
  'acpLogin.badPaste': '这不是此次登录的重定向 URL。登录后，请复制浏览器地址栏中的完整地址。',
  'acpLogin.pasteRejected': '代理未接受该重定向 URL。请重新开始登录。',
};

export const zhHant = {
  'acpLogin.signIn': '登入',
  'acpLogin.agent': '代理登入',
  'acpLogin.terminal': '終端',
  'acpLogin.method': '登入方式',
  'acpLogin.waiting': '正在等待代理開啟的登入視窗。',
  'acpLogin.signing': '登入中',
  'acpLogin.signed': '已登入',
  'acpLogin.failed': '登入未完成。',
  'acpLogin.timedOut': '登入已逾時。',
  'acpLogin.checkFailed': '無法讀取登入狀態。請重新開啟此列再試。',
  'acpLogin.badLink': '代理傳送的登入連結，Nunchiro 無法開啟。',
  'acpLogin.google': 'Google 帳戶',
  'acpLogin.open': '在瀏覽器中開啟',
  'acpLogin.waitingGoogle': '請在瀏覽器中使用 Google 登入。如果你在另一部裝置上登入，請貼上其瀏覽器最後停留的網址（以 http://127.0.0.1 開頭），然後按「傳送」。',
  'acpLogin.paste': '重新導向 URL',
  'acpLogin.send': '傳送',
  'acpLogin.badPaste': '這不是此次登入的重新導向 URL。登入後，請複製瀏覽器網址列中的完整網址。',
  'acpLogin.pasteRejected': '代理未接受該重新導向 URL。請重新開始登入。',
};

export const es = {
  'acpLogin.signIn': 'Iniciar sesión',
  'acpLogin.agent': 'Inicio de sesión del agente',
  'acpLogin.terminal': 'Terminal',
  'acpLogin.method': 'Método de inicio de sesión',
  'acpLogin.waiting': 'Esperando la ventana de inicio de sesión que abrió el agente.',
  'acpLogin.signing': 'Iniciando sesión',
  'acpLogin.signed': 'Sesión iniciada',
  'acpLogin.failed': 'El inicio de sesión no terminó.',
  'acpLogin.timedOut': 'El inicio de sesión caducó.',
  'acpLogin.checkFailed': 'No se pudo leer el estado del inicio de sesión. Abre esta fila otra vez para reintentar.',
  'acpLogin.badLink': 'El agente envió un enlace de inicio de sesión que Nunchiro no puede abrir.',
  'acpLogin.google': 'Cuenta de Google',
  'acpLogin.open': 'Abrir en el navegador',
  'acpLogin.waitingGoogle': 'Inicia sesión con Google en tu navegador. Si iniciaste sesión en otro dispositivo, pega la dirección en la que terminó su navegador (empieza por http://127.0.0.1) y pulsa Enviar.',
  'acpLogin.paste': 'URL de redirección',
  'acpLogin.send': 'Enviar',
  'acpLogin.badPaste': 'Esa no es la URL de redirección de este inicio de sesión. Después de iniciar sesión, copia la dirección completa de la barra de direcciones del navegador.',
  'acpLogin.pasteRejected': 'El agente no aceptó esa URL de redirección. Empieza de nuevo el inicio de sesión.',
};

export const fr = {
  'acpLogin.signIn': 'Se connecter',
  'acpLogin.agent': 'Connexion de l’agent',
  'acpLogin.terminal': 'Terminal',
  'acpLogin.method': 'Méthode de connexion',
  'acpLogin.waiting': 'En attente de la fenêtre de connexion ouverte par l’agent.',
  'acpLogin.signing': 'Connexion en cours',
  'acpLogin.signed': 'Connecté',
  'acpLogin.failed': 'La connexion n’a pas abouti.',
  'acpLogin.timedOut': 'La connexion a expiré.',
  'acpLogin.checkFailed': 'Impossible de lire l’état de connexion. Rouvrez cette ligne pour réessayer.',
  'acpLogin.badLink': 'L’agent a envoyé un lien de connexion que Nunchiro ne peut pas ouvrir.',
  'acpLogin.google': 'Compte Google',
  'acpLogin.open': 'Ouvrir dans le navigateur',
  'acpLogin.waitingGoogle': 'Connectez-vous avec Google dans votre navigateur. Si vous vous êtes connecté sur un autre appareil, collez l’adresse sur laquelle son navigateur s’est arrêté (elle commence par http://127.0.0.1) et appuyez sur Envoyer.',
  'acpLogin.paste': 'URL de redirection',
  'acpLogin.send': 'Envoyer',
  'acpLogin.badPaste': 'Ce n’est pas l’URL de redirection de cette connexion. Après vous être connecté, copiez l’adresse complète depuis la barre d’adresse du navigateur.',
  'acpLogin.pasteRejected': 'L’agent n’a pas accepté cette URL de redirection. Recommencez la connexion.',
};

export const pt = {
  'acpLogin.signIn': 'Entrar',
  'acpLogin.agent': 'Login do agente',
  'acpLogin.terminal': 'Terminal',
  'acpLogin.method': 'Método de login',
  'acpLogin.waiting': 'Aguardando a janela de login aberta pelo agente.',
  'acpLogin.signing': 'Entrando',
  'acpLogin.signed': 'Conectado',
  'acpLogin.failed': 'O login não terminou.',
  'acpLogin.timedOut': 'O login expirou.',
  'acpLogin.checkFailed': 'Não foi possível ler o estado do login. Abra esta linha de novo para tentar outra vez.',
  'acpLogin.badLink': 'O agente enviou um link de login que o Nunchiro não consegue abrir.',
  'acpLogin.google': 'Conta do Google',
  'acpLogin.open': 'Abrir no navegador',
  'acpLogin.waitingGoogle': 'Entre com o Google no seu navegador. Se você entrou em outro dispositivo, cole o endereço em que o navegador dele terminou (começa com http://127.0.0.1) e pressione Enviar.',
  'acpLogin.paste': 'URL de redirecionamento',
  'acpLogin.send': 'Enviar',
  'acpLogin.badPaste': 'Esta não é a URL de redirecionamento deste login. Depois de entrar, copie o endereço completo da barra de endereços do navegador.',
  'acpLogin.pasteRejected': 'O agente não aceitou essa URL de redirecionamento. Comece o login de novo.',
};
