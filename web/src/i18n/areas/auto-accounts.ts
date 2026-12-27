// Settings > Model routing, "Auto may use" (features/AutoAccounts.tsx): the accounts that Auto may start work on.
declare module '../index' {
  interface AreaKeys {
    'autoUse.title': true;
    'autoUse.desc': true;
    'autoUse.left': true;
    'autoUse.resets': true;
    'autoUse.leftToday': true;
    'autoUse.noRoom': true;
    'autoUse.signedOut': true;
    'autoUse.unchecked': true;
    'autoUse.metered': true;
    'autoUse.folder': true;
    'autoUse.paid': true;
    'autoUse.limitFirst': true;
    'autoUse.openLimit': true;
    'autoUse.antigravity': true;
    'autoUse.onlyPaid': true;
    'autoUse.nothing': true;
    'autoUse.spent': true;
    'autoUse.incomplete': true;
    'autoUse.unreadable': true;
    'autoUse.offRefusal': true;
    'autoUse.max': true;
  }
}

export const en = {
  'autoUse.title': "Auto may use",
  'autoUse.desc': "Applies to all styles. An account that is off still works in a session that you open yourself.",
  'autoUse.left': "{pct}% left",
  'autoUse.resets': "resets {when}",
  'autoUse.leftToday': "left today",
  'autoUse.noRoom': "Room left is not known yet",
  'autoUse.signedOut': "Signed out",
  'autoUse.unchecked': "The plan could not be checked",
  'autoUse.metered': "Pays per use here",
  'autoUse.folder': "This account's folder cannot be read",
  'autoUse.paid': "Used when no plan has room",
  'autoUse.limitFirst': "Set a limit first",
  'autoUse.openLimit': "Open its page in Providers",
  'autoUse.antigravity': "Auto cannot use it yet: Nunchiro cannot check its plan. It works when a task names it.",
  'autoUse.onlyPaid': "Auto uses only paid accounts now.",
  'autoUse.nothing': "No account is on for Auto, so it starts no work.",
  'autoUse.spent': "OpenRouter limit reached. Auto starts no work there.",
  'autoUse.incomplete': "The account list could not be read completely. Nothing is saved until it is repaired.",
  'autoUse.unreadable': "The saved list cannot be read. Choose again.",
  'autoUse.offRefusal': "No account is on for Auto. Turn one on in Settings > Model routing.",
  'autoUse.max': "Auto can use at most 64 accounts.",
};
export const ko = {
  'autoUse.title': "자동이 쓸 수 있는 계정",
  'autoUse.desc': "모든 방식에 적용됩니다. 꺼진 계정도 직접 여는 세션에서는 그대로 쓸 수 있습니다.",
  'autoUse.left': "{pct}% 남음",
  'autoUse.resets': "{when} 초기화",
  'autoUse.leftToday': "오늘 남음",
  'autoUse.noRoom': "남은 사용량을 아직 모릅니다",
  'autoUse.signedOut': "로그아웃됨",
  'autoUse.unchecked': "요금제를 확인하지 못했습니다",
  'autoUse.metered': "여기서는 사용한 만큼 요금을 냅니다",
  'autoUse.folder': "이 계정의 폴더를 읽을 수 없습니다",
  'autoUse.paid': "여유 있는 요금제가 없을 때 사용",
  'autoUse.limitFirst': "먼저 한도를 정하세요",
  'autoUse.openLimit': "제공자에서 해당 페이지 열기",
  'autoUse.antigravity': "자동은 아직 사용할 수 없습니다. Nunchiro가 요금제를 확인할 수 없기 때문입니다. 작업에서 직접 지정하면 동작합니다.",
  'autoUse.onlyPaid': "지금 자동은 유료 계정만 사용합니다.",
  'autoUse.nothing': "자동에 켜진 계정이 없어 작업을 시작하지 않습니다.",
  'autoUse.spent': "OpenRouter 한도에 도달했습니다. 자동은 그곳에서 작업을 시작하지 않습니다.",
  'autoUse.incomplete': "계정 목록을 완전히 읽지 못했습니다. 복구될 때까지 아무것도 저장되지 않습니다.",
  'autoUse.unreadable': "저장된 목록을 읽을 수 없습니다. 다시 선택하세요.",
  'autoUse.offRefusal': "자동에 켜진 계정이 없습니다. 설정 > Model routing에서 하나를 켜세요.",
  'autoUse.max': "자동은 계정을 최대 64개까지 쓸 수 있습니다.",
};
export const ja = {
  'autoUse.title': "自動で使えるアカウント",
  'autoUse.desc': "すべてのスタイルに適用されます。オフのアカウントも、自分で開くセッションでは使えます。",
  'autoUse.left': "残り {pct}%",
  'autoUse.resets': "{when} にリセット",
  'autoUse.leftToday': "今日の残り",
  'autoUse.noRoom': "残量はまだ不明です",
  'autoUse.signedOut': "サインアウト済み",
  'autoUse.unchecked': "プランを確認できませんでした",
  'autoUse.metered': "ここでは従量課金です",
  'autoUse.folder': "このアカウントのフォルダーを読み取れません",
  'autoUse.paid': "空きのあるプランがないときに使用",
  'autoUse.limitFirst': "先に上限を設定してください",
  'autoUse.openLimit': "プロバイダーのページを開く",
  'autoUse.antigravity': "自動ではまだ使えません。Nunchiro がプランを確認できないためです。タスクで指定すれば動作します。",
  'autoUse.onlyPaid': "現在、自動は有料アカウントだけを使います。",
  'autoUse.nothing': "自動でオンのアカウントがないため、作業を開始しません。",
  'autoUse.spent': "OpenRouter の上限に達しました。自動はそこで作業を開始しません。",
  'autoUse.incomplete': "アカウント一覧を完全に読み取れませんでした。修復されるまで何も保存されません。",
  'autoUse.unreadable': "保存された一覧を読み取れません。もう一度選んでください。",
  'autoUse.offRefusal': "自動でオンのアカウントがありません。設定 > モデルの振り分け で 1 つオンにしてください。",
  'autoUse.max': "自動で使えるアカウントは最大 64 件です。",
};
export const zhHans = {
  'autoUse.title': "自动可以使用的账户",
  'autoUse.desc': "适用于所有方式。关闭的账户在你自己打开的会话中仍可使用。",
  'autoUse.left': "剩余 {pct}%",
  'autoUse.resets': "{when} 重置",
  'autoUse.leftToday': "今日剩余",
  'autoUse.noRoom': "尚不清楚剩余用量",
  'autoUse.signedOut': "已退出登录",
  'autoUse.unchecked': "无法检查套餐",
  'autoUse.metered': "此处按用量付费",
  'autoUse.folder': "无法读取此账户的文件夹",
  'autoUse.paid': "没有套餐有余量时使用",
  'autoUse.limitFirst': "请先设置上限",
  'autoUse.openLimit': "在提供商中打开其页面",
  'autoUse.antigravity': "自动暂时无法使用它：Nunchiro 无法检查其套餐。任务指定它时可以使用。",
  'autoUse.onlyPaid': "自动目前只使用付费账户。",
  'autoUse.nothing': "没有为自动开启的账户，因此不会开始任何工作。",
  'autoUse.spent': "已达到 OpenRouter 上限。自动不会在那里开始工作。",
  'autoUse.incomplete': "无法完整读取账户列表。修复之前不会保存任何内容。",
  'autoUse.unreadable': "无法读取已保存的列表。请重新选择。",
  'autoUse.offRefusal': "没有为自动开启的账户。请在“设置 > 模型路由”中开启一个。",
  'autoUse.max': "自动最多可以使用 64 个账户。",
};
export const zhHant = {
  'autoUse.title': "自動可以使用的帳戶",
  'autoUse.desc': "適用於所有方式。關閉的帳戶在你自己開啟的工作階段中仍可使用。",
  'autoUse.left': "剩餘 {pct}%",
  'autoUse.resets': "{when} 重置",
  'autoUse.leftToday': "今日剩餘",
  'autoUse.noRoom': "尚不清楚剩餘用量",
  'autoUse.signedOut': "已登出",
  'autoUse.unchecked': "無法檢查方案",
  'autoUse.metered': "此處按用量付費",
  'autoUse.folder': "無法讀取此帳戶的資料夾",
  'autoUse.paid': "沒有方案有餘量時使用",
  'autoUse.limitFirst': "請先設定上限",
  'autoUse.openLimit': "在提供者中開啟其頁面",
  'autoUse.antigravity': "自動暫時無法使用它：Nunchiro 無法檢查其方案。任務指定它時可以使用。",
  'autoUse.onlyPaid': "自動目前只使用付費帳戶。",
  'autoUse.nothing': "沒有為自動開啟的帳戶，因此不會開始任何工作。",
  'autoUse.spent': "已達到 OpenRouter 上限。自動不會在那裡開始工作。",
  'autoUse.incomplete': "無法完整讀取帳戶清單。修復之前不會儲存任何內容。",
  'autoUse.unreadable': "無法讀取已儲存的清單。請重新選擇。",
  'autoUse.offRefusal': "沒有為自動開啟的帳戶。請在「設定 > 模型路由」中開啟一個。",
  'autoUse.max': "自動最多可以使用 64 個帳戶。",
};
export const es = {
  'autoUse.title': "Automático puede usar",
  'autoUse.desc': "Se aplica a todos los estilos. Una cuenta desactivada sigue funcionando en una sesión que abras tú.",
  'autoUse.left': "Queda {pct} %",
  'autoUse.resets': "se restablece: {when}",
  'autoUse.leftToday': "disponibles hoy",
  'autoUse.noRoom': "Aún no se sabe cuánto queda",
  'autoUse.signedOut': "Sesión cerrada",
  'autoUse.unchecked': "No se pudo comprobar el plan",
  'autoUse.metered': "Aquí paga por uso",
  'autoUse.folder': "No se puede leer la carpeta de esta cuenta",
  'autoUse.paid': "Se usa cuando ningún plan tiene margen",
  'autoUse.limitFirst': "Primero define un límite",
  'autoUse.openLimit': "Abrir su página en Proveedores",
  'autoUse.antigravity': "Automático aún no puede usarla: Nunchiro no puede comprobar su plan. Funciona cuando una tarea la nombra.",
  'autoUse.onlyPaid': "Automático ahora solo usa cuentas de pago.",
  'autoUse.nothing': "No hay ninguna cuenta activada para Automático, así que no inicia ningún trabajo.",
  'autoUse.spent': "Límite de OpenRouter alcanzado. Automático no inicia trabajo allí.",
  'autoUse.incomplete': "No se pudo leer la lista de cuentas por completo. No se guarda nada hasta que se repare.",
  'autoUse.unreadable': "No se puede leer la lista guardada. Elige de nuevo.",
  'autoUse.offRefusal': "No hay ninguna cuenta activada para Automático. Activa una en Ajustes > Enrutamiento de modelos.",
  'autoUse.max': "Automático puede usar 64 cuentas como máximo.",
};
export const fr = {
  'autoUse.title': "Auto peut utiliser",
  'autoUse.desc': "S’applique à tous les styles. Un compte désactivé fonctionne toujours dans une session que vous ouvrez vous-même.",
  'autoUse.left': "{pct} % restants",
  'autoUse.resets': "réinitialisation : {when}",
  'autoUse.leftToday': "restants aujourd’hui",
  'autoUse.noRoom': "La marge restante n’est pas encore connue",
  'autoUse.signedOut': "Déconnecté",
  'autoUse.unchecked': "Le forfait n’a pas pu être vérifié",
  'autoUse.metered': "Paiement à l’usage ici",
  'autoUse.folder': "Le dossier de ce compte est illisible",
  'autoUse.paid': "Utilisé quand aucun forfait n’a de marge",
  'autoUse.limitFirst': "Définissez d’abord une limite",
  'autoUse.openLimit': "Ouvrir sa page dans Fournisseurs",
  'autoUse.antigravity': "Auto ne peut pas encore l’utiliser : Nunchiro ne peut pas vérifier son forfait. Il fonctionne quand une tâche le nomme.",
  'autoUse.onlyPaid': "Auto n’utilise plus que des comptes payants.",
  'autoUse.nothing': "Aucun compte n’est activé pour Auto, qui ne lance donc aucun travail.",
  'autoUse.spent': "Limite OpenRouter atteinte. Auto n’y lance aucun travail.",
  'autoUse.incomplete': "La liste des comptes n’a pas pu être lue en entier. Rien n’est enregistré tant qu’elle n’est pas réparée.",
  'autoUse.unreadable': "La liste enregistrée est illisible. Choisissez à nouveau.",
  'autoUse.offRefusal': "Aucun compte n’est activé pour Auto. Activez-en un dans Réglages > Routage des modèles.",
  'autoUse.max': "Auto peut utiliser 64 comptes au maximum.",
};
export const pt = {
  'autoUse.title': "Automático pode usar",
  'autoUse.desc': "Vale para todos os estilos. Uma conta desativada continua funcionando em uma sessão que você mesmo abrir.",
  'autoUse.left': "{pct}% restantes",
  'autoUse.resets': "redefine: {when}",
  'autoUse.leftToday': "restantes hoje",
  'autoUse.noRoom': "Ainda não se sabe quanto resta",
  'autoUse.signedOut': "Sessão encerrada",
  'autoUse.unchecked': "Não foi possível verificar o plano",
  'autoUse.metered': "Aqui paga por uso",
  'autoUse.folder': "Não é possível ler a pasta desta conta",
  'autoUse.paid': "Usado quando nenhum plano tem margem",
  'autoUse.limitFirst': "Defina primeiro um limite",
  'autoUse.openLimit': "Abrir a página em Provedores",
  'autoUse.antigravity': "Automático ainda não pode usá-la: o Nunchiro não consegue verificar o plano. Funciona quando uma tarefa a indica.",
  'autoUse.onlyPaid': "Automático agora usa apenas contas pagas.",
  'autoUse.nothing': "Nenhuma conta está ativada para Automático, por isso nenhum trabalho é iniciado.",
  'autoUse.spent': "Limite do OpenRouter atingido. Automático não inicia trabalho nele.",
  'autoUse.incomplete': "Não foi possível ler a lista de contas por completo. Nada é salvo até ela ser reparada.",
  'autoUse.unreadable': "Não é possível ler a lista salva. Escolha novamente.",
  'autoUse.offRefusal': "Nenhuma conta está ativada para Automático. Ative uma em Configurações > Roteamento de modelos.",
  'autoUse.max': "Automático pode usar no máximo 64 contas.",
};
