// Owner 2026-11-16: Settings > Team (features/team.tsx): teammates with a name, a job and a memory of their own.
declare module '../index' {
  interface AreaKeys {
    'field.place': true;
    'team.title': true;
    'team.desc': true;
    'team.name': true;
    'team.job': true;
    'team.required': true;
    'team.nameMax': true;
    'team.jobHint': true;
    'team.where': true;
    'team.whereTip': true;
    'team.home': true;
    'team.agent': true;
    'team.save': true;
    'team.cancel': true;
    'team.editOf': true;
    'team.about': true;
    'team.removeAsk': true;
    'team.removeSeat': true;
    'team.removeSchedules.one': true;
    'team.removeSchedules.other': true;
    'team.form': true;
    'team.edit': true;
    'team.remove': true;
  }
}

export const en = {
  'field.place': "How this place works", // ticket 1099, English only until ticket 1035
  'team.title': "Model routing",
  'team.desc': "The accounts that Auto may use, and the style that Auto follows.",
  'team.name': "Name",
  'team.job': "Job",
  'team.required': "required",
  'team.nameMax': "A name has at most 40 characters.",
  'team.jobHint': "One or two lines: what this bot is for.",
  'team.where': "Works in",
  'team.whereTip': "A project bot works in that project and joins its room. Home bots share one folder and one room.",
  'team.home': "Bots (no project)",
  'team.agent': "Agent",
  'team.save': "Save",
  'team.cancel': "Cancel",
  'team.editOf': "Edit {name}",
  'team.about': "About {label}",
  'team.removeAsk': "Remove {name}? Its memory file stays on this Mac.",
  'team.removeSeat': "Its open session ends.",
  'team.removeSchedules.one': "Its schedule is switched off.",
  'team.removeSchedules.other': "Its {n} schedules are switched off.",
  'team.form': "Bot",
  'team.edit': "Edit",
  'team.remove': "Remove",
};
export const ko = {
  'team.title': "Model routing",
  'team.desc': "자동이 쓸 수 있는 계정과, 자동이 따르는 방식.",
  'team.name': "이름",
  'team.job': "직무",
  'team.required': "필수",
  'team.nameMax': "이름은 최대 40자입니다.",
  'team.jobHint': "한두 줄로 이 봇의 역할을 적습니다.",
  'team.where': "일하는 곳",
  'team.whereTip': '프로젝트 봇은 그 프로젝트에서 일하고 그 프로젝트의 대화방에 들어갑니다. 홈 봇들은 폴더 하나와 대화방 하나를 함께 씁니다.',
  'team.home': '봇 (프로젝트 없음)',
  'team.agent': "에이전트",
  'team.save': "저장",
  'team.cancel': "취소",
  'team.editOf': "{name} 편집",
  'team.about': "{label} 설명",
  'team.removeAsk': "{name}을(를) 제거하시겠습니까? 기억 파일은 이 Mac에 남습니다.",
  'team.removeSeat': "열린 세션은 종료됩니다.",
  'team.removeSchedules.one': "예약 1개가 꺼집니다.",
  'team.removeSchedules.other': "예약 {n}개가 꺼집니다.",
  'team.form': "봇",
  'team.edit': "편집",
  'team.remove': "제거",
  'field.place': '작업 방식',
};
export const ja = {
  'team.title': "モデルの振り分け",
  'team.desc': "自動が使えるアカウントと、自動が従うスタイル。",
  'team.name': "名前",
  'team.job': "役割",
  'team.required': "必須",
  'team.nameMax': "名前は最大 40 文字です。",
  'team.jobHint': "1、2 行で：このボットの目的を書きます。",
  'team.where': "作業場所",
  'team.whereTip': 'プロジェクトのボットはそのプロジェクトで作業し、そのルームに参加します。ホームのボットは 1 つのフォルダーと 1 つのルームを共有します。',
  'team.home': 'ボット（プロジェクトなし）',
  'team.agent': "エージェント",
  'team.save': "保存",
  'team.cancel': "キャンセル",
  'team.editOf': "{name} を編集",
  'team.about': "{label} について",
  'team.removeAsk': "{name} を削除しますか？記憶ファイルはこの Mac に残ります。",
  'team.removeSeat': "開いているセッションは終了します。",
  'team.removeSchedules.one': "スケジュールはオフになります。",
  'team.removeSchedules.other': "スケジュール {n} 件がオフになります。",
  'team.form': "ボット",
  'team.edit': "編集",
  'team.remove': "削除",
  'field.place': 'この場の仕組み',
};
export const zhHans = {
  'team.title': "模型路由",
  'team.desc': "自动可以使用的账户，以及自动遵循的方式。",
  'team.name': "名称",
  'team.job': "职责",
  'team.required': "必填",
  'team.nameMax': "名称最多 40 个字符。",
  'team.jobHint': "一两行：这个机器人是做什么的。",
  'team.where': "工作位置",
  'team.whereTip': '项目机器人在该项目中工作，并加入该项目的聊天室。主目录机器人共用一个文件夹和一个聊天室。',
  'team.home': '机器人（无项目）',
  'team.agent': "代理",
  'team.save': "保存",
  'team.cancel': "取消",
  'team.editOf': "编辑 {name}",
  'team.about': "关于 {label}",
  'team.removeAsk': "移除 {name}？它的记忆文件会保留在此 Mac 上。",
  'team.removeSeat': "它打开的会话会结束。",
  'team.removeSchedules.one': "它的定时任务会被关闭。",
  'team.removeSchedules.other': "它的 {n} 个定时任务会被关闭。",
  'team.form': "机器人",
  'team.edit': "编辑",
  'team.remove': "移除",
  'field.place': '此处的工作方式',
};
export const zhHant = {
  'team.title': "模型路由",
  'team.desc': "自動可以使用的帳戶，以及自動遵循的方式。",
  'team.name': "名稱",
  'team.job': "職責",
  'team.required': "必填",
  'team.nameMax': "名稱最多 40 個字元。",
  'team.jobHint': "一兩行：這個機器人是做什麼的。",
  'team.where': "工作位置",
  'team.whereTip': '專案機器人在該專案中工作，並加入該專案的聊天室。家目錄機器人共用一個資料夾和一個聊天室。',
  'team.home': '機器人（無專案）',
  'team.agent': "代理",
  'team.save': "儲存",
  'team.cancel': "取消",
  'team.editOf': "編輯 {name}",
  'team.about': "關於{label}",
  'team.removeAsk': '移除 {name}？它的記憶檔案會保留在此 Mac 上。',
  'team.removeSeat': "它開啟中的工作階段會結束。",
  'team.removeSchedules.one': "它的排程會被關閉。",
  'team.removeSchedules.other': "它的 {n} 個排程會被關閉。",
  'team.form': "機器人",
  'team.edit': "編輯",
  'team.remove': '移除',
  'field.place': '此處的運作方式',
};
export const es = {
  'team.title': "Enrutamiento de modelos",
  'team.desc': "Las cuentas que Automático puede usar y el estilo que sigue.",
  'team.name': "Nombre",
  'team.job': "Función",
  'team.required': "obligatorio",
  'team.nameMax': "El nombre tiene como máximo 40 caracteres.",
  'team.jobHint': "Una o dos líneas: para qué sirve este bot.",
  'team.where': "Trabaja en",
  'team.whereTip': 'Un bot de proyecto trabaja en ese proyecto y entra en su sala. Los bots de Inicio comparten una carpeta y una sala.',
  'team.home': 'Bots (sin proyecto)',
  'team.agent': "Agente",
  'team.save': "Guardar",
  'team.cancel': "Cancelar",
  'team.editOf': "Editar {name}",
  'team.about': "Acerca de {label}",
  'team.removeAsk': "¿Quitar {name}? Su archivo de memoria se queda en este Mac.",
  'team.removeSeat': "Su sesión abierta termina.",
  'team.removeSchedules.one': "Su programación se desactiva.",
  'team.removeSchedules.other': "Sus {n} programaciones se desactivan.",
  'team.form': "Bot",
  'team.edit': "Editar",
  'team.remove': "Quitar",
  'field.place': 'Cómo funciona este lugar',
};
export const fr = {
  'team.title': "Routage des modèles",
  'team.desc': "Les comptes qu’Auto peut utiliser et le style qu’Auto suit.",
  'team.name': "Nom",
  'team.job': "Mission",
  'team.required': "obligatoire",
  'team.nameMax': "Un nom a 40 caractères au plus.",
  'team.jobHint': "Une ou deux lignes : à quoi sert ce bot.",
  'team.where': "Travaille dans",
  'team.whereTip': 'Un bot de projet travaille dans ce projet et rejoint sa salle. Les bots de l’accueil partagent un dossier et une salle.',
  'team.home': 'Bots (aucun projet)',
  'team.agent': "Agent",
  'team.save': "Enregistrer",
  'team.cancel': "Annuler",
  'team.editOf': "Modifier {name}",
  'team.about': "À propos de {label}",
  'team.removeAsk': "Retirer {name} ? Son fichier de mémoire reste sur ce Mac.",
  'team.removeSeat': "Sa session ouverte se termine.",
  'team.removeSchedules.one': "Sa planification est désactivée.",
  'team.removeSchedules.other': "Ses {n} planifications sont désactivées.",
  'team.form': "Bot",
  'team.edit': "Modifier",
  'team.remove': "Retirer",
  'field.place': 'Fonctionnement de ce lieu',
};
export const pt = {
  'team.title': "Roteamento de modelos",
  'team.desc': "As contas que o Automático pode usar e o estilo que ele segue.",
  'team.name': "Nome",
  'team.job': "Função",
  'team.required': "obrigatório",
  'team.nameMax': "O nome tem no máximo 40 caracteres.",
  'team.jobHint': "Uma ou duas linhas: para que serve este bot.",
  'team.where': "Trabalha em",
  'team.whereTip': 'Um bot de projeto trabalha nesse projeto e entra na sala dele. Os bots do Início compartilham uma pasta e uma sala.',
  'team.home': 'Bots (sem projeto)',
  'team.agent': "Agente",
  'team.save': "Salvar",
  'team.cancel': "Cancelar",
  'team.editOf': "Editar {name}",
  'team.about': "Sobre {label}",
  'team.removeAsk': "Remover {name}? O arquivo de memória dele fica neste Mac.",
  'team.removeSeat': "A sessão aberta dele termina.",
  'team.removeSchedules.one': "O agendamento dele é desativado.",
  'team.removeSchedules.other': "Os {n} agendamentos dele são desativados.",
  'team.form': "Bot",
  'team.edit': "Editar",
  'team.remove': "Remover",
  'field.place': 'Como este lugar funciona',
};
