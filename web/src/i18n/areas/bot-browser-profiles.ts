// Settings > Browser: per-profile allowed hosts and bot browser profile bindings.
declare module '../index' {
  interface AreaKeys {
    'bprofiles.removeBound': true;
    'bprofiles.hostsTitle': true;
    'bprofiles.hostsListLabel': true;
    'bprofiles.hostsEmpty': true;
    'bprofiles.hostsHint': true;
    'bprofiles.addHostLabel': true;
    'bprofiles.addHostBtn': true;
    'bprofiles.removeHost': true;
    'bprofiles.hostBad': true;
    'bprofiles.hostsMax': true;
    'bprofiles.botsTitle': true;
    'bprofiles.botsLede': true;
    'bprofiles.botsDisabledWarning': true;
    'bprofiles.botsNeedProfile': true;
    'bprofiles.botsEmptyLabel': true;
    'bprofiles.botsEmptyDesc': true;
    'bprofiles.botUnbound': true;
    'bprofiles.botUnboundDesc': true;
    'bprofiles.botBoundHosts': true;
    'bprofiles.botBoundNoHosts': true;
    'bprofiles.botSelectLabel': true;
    'bprofiles.botRemovedName': true;
    'bprofiles.botUnbind': true;
    'field.browserBotProfiles': true;
  }
}

export const en = {
  'bprofiles.removeBound': 'Unbind bots from this profile first',
  'bprofiles.hostsTitle': 'Allowed hosts',
  'bprofiles.hostsListLabel': 'Allowed hosts for {name}',
  'bprofiles.hostsEmpty': 'No allowed hosts yet. Bots bound to this profile stay blocked until you add a host.',
  'bprofiles.hostsHint': 'Each domain also allows its subdomains (example.com matches app.example.com). Add sign-in or OAuth hosts explicitly if needed.',
  'bprofiles.addHostLabel': 'Add allowed host for {name}',
  'bprofiles.addHostBtn': 'Add host',
  'bprofiles.removeHost': 'Remove {host} from {name}',
  'bprofiles.hostBad': 'Enter a bare hostname or IP address such as example.com without wildcards, schemes or paths.',
  'bprofiles.hostsMax': 'A profile can list at most {n} allowed hosts.',
  'bprofiles.botsTitle': 'Bot profile bindings',
  'bprofiles.botsLede': 'Bind a bot to one named profile so it opens only that profile and its allowed hosts. Profiles start fresh; sign in once with Take control. Changing or unbinding closes open views and drops queued browser actions.',
  'bprofiles.botsDisabledWarning': 'New bot profile bindings are disabled while Agent browsers are Shared. Existing bots can still be unbound, or switch Agent browsers to Sealed first.',
  'bprofiles.botsNeedProfile': 'Add a named browser profile above before binding a bot.',
  'bprofiles.botsEmptyLabel': 'No bots yet',
  'bprofiles.botsEmptyDesc': 'Create a bot in Bots to assign it a dedicated browser profile here.',
  'bprofiles.botUnbound': 'None (sealed)',
  'bprofiles.botUnboundDesc': 'No dedicated profile bound; uses a sealed browser unless private.',
  'bprofiles.botBoundHosts': 'Allowed hosts: {hosts}',
  'bprofiles.botBoundNoHosts': 'No allowed hosts on this profile yet; add at least one above so this bot can browse.',
  'bprofiles.botSelectLabel': 'Browser profile for {name}',
  'bprofiles.botRemovedName': 'Removed bot ({name})',
  'bprofiles.botUnbind': 'Unbind',
  'field.browserBotProfiles': 'Bot profile bindings',
};

export const ko = {
  'bprofiles.removeBound': '먼저 이 프로필에 연결된 봇을 해제하세요',
  'bprofiles.hostsTitle': '허용 호스트',
  'bprofiles.hostsListLabel': '{name}의 허용 호스트',
  'bprofiles.hostsEmpty': '아직 허용 호스트가 없습니다. 호스트를 추가하기 전까지 이 프로필에 연결된 봇은 탐색할 수 없습니다.',
  'bprofiles.hostsHint': '각 도메인은 하위 도메인도 함께 허용합니다(예: example.com은 app.example.com 포함). 필요하면 로그인이나 OAuth 호스트도 따로 추가하세요.',
  'bprofiles.addHostLabel': '{name}에 허용 호스트 추가',
  'bprofiles.addHostBtn': '호스트 추가',
  'bprofiles.removeHost': '{name}에서 {host} 제거',
  'bprofiles.hostBad': '와일드카드, 스킴, 경로 없이 example.com 같은 호스트 이름이나 IP 주소를 입력하세요.',
  'bprofiles.hostsMax': '프로필당 허용 호스트는 최대 {n}개까지 등록할 수 있습니다.',
  'bprofiles.botsTitle': '봇 프로필 연결',
  'bprofiles.botsLede': '봇을 이름 있는 프로필 하나에 연결하면 그 프로필과 허용 호스트에서만 열립니다. 프로필은 빈 상태로 시작하므로 제어 가져오기로 한 번 로그인하세요. 변경하거나 해제하면 열린 화면을 닫고 대기 중인 동작을 취소합니다.',
  'bprofiles.botsDisabledWarning': '에이전트 브라우저가 공유됨 상태일 때는 새 봇 프로필 연결이 비활성화됩니다. 기존 연결은 해제할 수 있으며, 새로 연결하려면 먼저 격리됨으로 전환하세요.',
  'bprofiles.botsNeedProfile': '봇을 연결하기 전에 위에서 이름 있는 브라우저 프로필을 추가하세요.',
  'bprofiles.botsEmptyLabel': '아직 봇이 없습니다',
  'bprofiles.botsEmptyDesc': '봇 화면에서 봇을 만든 뒤 여기에서 전용 브라우저 프로필을 연결하세요.',
  'bprofiles.botUnbound': '없음 (격리됨)',
  'bprofiles.botUnboundDesc': '연결된 전용 프로필이 없습니다. 비공개 좌석이 아니면 격리된 브라우저를 사용합니다.',
  'bprofiles.botBoundHosts': '허용 호스트: {hosts}',
  'bprofiles.botBoundNoHosts': '이 프로필에 허용 호스트가 아직 없습니다. 봇이 탐색할 수 있도록 위에서 하나 이상 추가하세요.',
  'bprofiles.botSelectLabel': '{name}의 브라우저 프로필',
  'bprofiles.botRemovedName': '삭제된 봇 ({name})',
  'bprofiles.botUnbind': '연결 해제',
  'field.browserBotProfiles': '봇 프로필 연결',
};

export const ja = {
  'bprofiles.removeBound': '先にこのプロファイルに紐付いたボットを解除してください',
  'bprofiles.hostsTitle': '許可ホスト',
  'bprofiles.hostsListLabel': '{name} の許可ホスト',
  'bprofiles.hostsEmpty': '許可ホストがまだありません。ホストを追加するまで、このプロファイルに紐付いたボットは閲覧できません。',
  'bprofiles.hostsHint': '各ドメインはサブドメインも許可します（例: example.com は app.example.com を含む）。必要に応じてログインや OAuth ホストも明示的に追加してください。',
  'bprofiles.addHostLabel': '{name} に許可ホストを追加',
  'bprofiles.addHostBtn': 'ホストを追加',
  'bprofiles.removeHost': '{name} から {host} を削除',
  'bprofiles.hostBad': 'ワイルドカード、スキーム、パスなしで example.com のようなホスト名または IP アドレスを入力してください。',
  'bprofiles.hostsMax': 'プロファイルごとに登録できる許可ホストは最大 {n} 件です。',
  'bprofiles.botsTitle': 'ボットのプロファイル紐付け',
  'bprofiles.botsLede': 'ボットを名前付きプロファイルに紐付けると、そのプロファイルと許可ホストのみを開きます。プロファイルは空の状態で始まるため、操作を引き継いで一度ログインしてください。変更または解除すると開いている画面を閉じ、待機中の操作を破棄します。',
  'bprofiles.botsDisabledWarning': 'エージェントブラウザが共有の間は新しいボットのプロファイル紐付けは無効です。既存の解除は可能ですが、新しく紐付けるには先に隔離へ切り替えてください。',
  'bprofiles.botsNeedProfile': 'ボットを紐付ける前に、上で名前付きブラウザプロファイルを追加してください。',
  'bprofiles.botsEmptyLabel': 'ボットはまだありません',
  'bprofiles.botsEmptyDesc': 'ボット画面でボットを作成すると、ここで専用のブラウザプロファイルを割り当てられます。',
  'bprofiles.botUnbound': 'なし (隔離)',
  'bprofiles.botUnboundDesc': '専用プロファイルは未設定です。プライベート席でない限り隔離ブラウザを使います。',
  'bprofiles.botBoundHosts': '許可ホスト: {hosts}',
  'bprofiles.botBoundNoHosts': 'このプロファイルに許可ホストがまだありません。ボットが閲覧できるよう上で 1 件以上追加してください。',
  'bprofiles.botSelectLabel': '{name} のブラウザプロファイル',
  'bprofiles.botRemovedName': '削除されたボット ({name})',
  'bprofiles.botUnbind': '解除',
  'field.browserBotProfiles': 'ボットのプロファイル紐付け',
};

export const zhHans = {
  'bprofiles.removeBound': '请先解除绑定到此配置文件的机器人',
  'bprofiles.hostsTitle': '允许的主机',
  'bprofiles.hostsListLabel': '{name} 允许的主机',
  'bprofiles.hostsEmpty': '尚未添加允许的主机。在添加主机前，绑定到此配置文件的机器人将被阻止浏览。',
  'bprofiles.hostsHint': '每个域名都会同时允许其子域名（例如 example.com 会匹配 app.example.com）。如需登录或 OAuth 主机，请单独添加。',
  'bprofiles.addHostLabel': '为 {name} 添加允许的主机',
  'bprofiles.addHostBtn': '添加主机',
  'bprofiles.removeHost': '从 {name} 移除 {host}',
  'bprofiles.hostBad': '请输入纯主机名或 IP 地址（如 example.com），不要包含通配符、协议或路径。',
  'bprofiles.hostsMax': '每个配置文件最多可列出 {n} 个允许的主机。',
  'bprofiles.botsTitle': '机器人配置文件绑定',
  'bprofiles.botsLede': '将机器人绑定到单个命名配置文件后，它只会打开该配置文件及其允许的主机。配置文件从空白开始，请通过接管控制登录一次。更改或解绑会关闭已打开的视图并丢弃排队中的浏览器操作。',
  'bprofiles.botsDisabledWarning': '当代理浏览器处于共享状态时，新建机器人配置文件绑定已禁用。仍可解除现有绑定，或先将代理浏览器切换为隔离。',
  'bprofiles.botsNeedProfile': '请先在上方添加命名浏览器配置文件，再绑定机器人。',
  'bprofiles.botsEmptyLabel': '暂无机器人',
  'bprofiles.botsEmptyDesc': '请先在机器人页面创建机器人，然后在此为其分配专用浏览器配置文件。',
  'bprofiles.botUnbound': '无（隔离）',
  'bprofiles.botUnboundDesc': '未绑定专用配置文件；除非为私密席位，否则使用隔离浏览器。',
  'bprofiles.botBoundHosts': '允许的主机：{hosts}',
  'bprofiles.botBoundNoHosts': '此配置文件尚未设置允许的主机；请先在上方至少添加一个，机器人才能浏览。',
  'bprofiles.botSelectLabel': '{name} 的浏览器配置文件',
  'bprofiles.botRemovedName': '已移除的机器人（{name}）',
  'bprofiles.botUnbind': '解绑',
  'field.browserBotProfiles': '机器人配置文件绑定',
};

export const zhHant = {
  'bprofiles.removeBound': '請先解除繫結至此設定檔的機器人',
  'bprofiles.hostsTitle': '允許的主機',
  'bprofiles.hostsListLabel': '{name} 允許的主機',
  'bprofiles.hostsEmpty': '尚未新增允許的主機。在新增主機前，繫結至此設定檔的機器人將無法瀏覽。',
  'bprofiles.hostsHint': '每個網域都會同時允許其子網域（例如 example.com 會符合 app.example.com）。如需登入或 OAuth 主機，請另外新增。',
  'bprofiles.addHostLabel': '為 {name} 新增允許的主機',
  'bprofiles.addHostBtn': '新增主機',
  'bprofiles.removeHost': '從 {name} 移除 {host}',
  'bprofiles.hostBad': '請輸入純主機名稱或 IP 位址（例如 example.com），不要包含萬用字元、通訊協定或路徑。',
  'bprofiles.hostsMax': '每個設定檔最多可列出 {n} 個允許的主機。',
  'bprofiles.botsTitle': '機器人設定檔繫結',
  'bprofiles.botsLede': '將機器人繫結至單一命名設定檔後，它只會開啟該設定檔及其允許的主機。設定檔從空白開始，請透過接管控制登入一次。變更或解除繫結會關閉已開啟的檢視並捨棄排隊中的瀏覽器動作。',
  'bprofiles.botsDisabledWarning': '當代理瀏覽器處於共用狀態時，新增機器人設定檔繫結已停用。仍可解除現有繫結，或先將代理瀏覽器切換為隔離。',
  'bprofiles.botsNeedProfile': '請先在上方新增命名瀏覽器設定檔，再繫結機器人。',
  'bprofiles.botsEmptyLabel': '尚無機器人',
  'bprofiles.botsEmptyDesc': '請先在機器人頁面建立機器人，然後在此為其指派專用瀏覽器設定檔。',
  'bprofiles.botUnbound': '無（隔離）',
  'bprofiles.botUnboundDesc': '未繫結專用設定檔；除非為私密席位，否則使用隔離瀏覽器。',
  'bprofiles.botBoundHosts': '允許的主機：{hosts}',
  'bprofiles.botBoundNoHosts': '此設定檔尚未設定允許的主機；請先在上方至少新增一個，機器人才能瀏覽。',
  'bprofiles.botSelectLabel': '{name} 的瀏覽器設定檔',
  'bprofiles.botRemovedName': '已移除的機器人（{name}）',
  'bprofiles.botUnbind': '解除繫結',
  'field.browserBotProfiles': '機器人設定檔繫結',
};

export const es = {
  'bprofiles.removeBound': 'Desvincula primero los bots de este perfil',
  'bprofiles.hostsTitle': 'Hosts permitidos',
  'bprofiles.hostsListLabel': 'Hosts permitidos para {name}',
  'bprofiles.hostsEmpty': 'Aún no hay hosts permitidos. Los bots vinculados a este perfil quedan bloqueados hasta que añadas un host.',
  'bprofiles.hostsHint': 'Cada dominio también permite sus subdominios (example.com incluye app.example.com). Si hace falta, añade los hosts de inicio de sesión u OAuth por separado.',
  'bprofiles.addHostLabel': 'Añadir host permitido para {name}',
  'bprofiles.addHostBtn': 'Añadir host',
  'bprofiles.removeHost': 'Quitar {host} de {name}',
  'bprofiles.hostBad': 'Escribe un nombre de host o dirección IP como example.com sin comodines, esquemas ni rutas.',
  'bprofiles.hostsMax': 'Un perfil puede listar como máximo {n} hosts permitidos.',
  'bprofiles.botsTitle': 'Vínculos de perfiles de bots',
  'bprofiles.botsLede': 'Vincula un bot a un perfil con nombre para usar solo ese perfil y sus hosts permitidos. Los perfiles empiezan vacíos; inicia sesión una vez con Tomar el control. Cambiar o desvincular cierra las vistas abiertas y descarta las acciones en cola.',
  'bprofiles.botsDisabledWarning': 'Los nuevos vínculos de perfiles de bots están desactivados mientras Navegadores de agentes está en Compartidos. Aún puedes desvincular bots existentes o cambiarlo primero a Aislados.',
  'bprofiles.botsNeedProfile': 'Añade primero un perfil con nombre arriba antes de vincular un bot.',
  'bprofiles.botsEmptyLabel': 'Aún no hay bots',
  'bprofiles.botsEmptyDesc': 'Crea un bot en Bots para asignarle aquí un perfil de navegador dedicado.',
  'bprofiles.botUnbound': 'Ninguno (aislado)',
  'bprofiles.botUnboundDesc': 'Sin perfil dedicado; usa un navegador aislado salvo si es privado.',
  'bprofiles.botBoundHosts': 'Hosts permitidos: {hosts}',
  'bprofiles.botBoundNoHosts': 'Este perfil aún no tiene hosts permitidos; añade al menos uno arriba para que este bot pueda navegar.',
  'bprofiles.botSelectLabel': 'Perfil del navegador para {name}',
  'bprofiles.botRemovedName': 'Bot eliminado ({name})',
  'bprofiles.botUnbind': 'Desvincular',
  'field.browserBotProfiles': 'Vínculos de perfiles de bots',
};

export const fr = {
  'bprofiles.removeBound': 'Détachez d’abord les bots liés à ce profil',
  'bprofiles.hostsTitle': 'Hôtes autorisés',
  'bprofiles.hostsListLabel': 'Hôtes autorisés pour {name}',
  'bprofiles.hostsEmpty': 'Aucun hôte autorisé pour le moment. Les bots liés à ce profil restent bloqués tant qu’aucun hôte n’est ajouté.',
  'bprofiles.hostsHint': 'Chaque domaine autorise aussi ses sous-domaines (example.com inclut app.example.com). Ajoutez séparément les hôtes de connexion ou OAuth si nécessaire.',
  'bprofiles.addHostLabel': 'Ajouter un hôte autorisé pour {name}',
  'bprofiles.addHostBtn': 'Ajouter un hôte',
  'bprofiles.removeHost': 'Retirer {host} de {name}',
  'bprofiles.hostBad': 'Saisissez un nom d’hôte ou une adresse IP comme example.com sans caractère générique, protocole ni chemin.',
  'bprofiles.hostsMax': 'Un profil peut contenir au maximum {n} hôtes autorisés.',
  'bprofiles.botsTitle': 'Associations de profils des bots',
  'bprofiles.botsLede': 'Associez un bot à un profil nommé pour qu’il n’ouvre que ce profil et ses hôtes autorisés. Les profils démarrent vierges ; connectez-vous une fois avec Prendre le contrôle. Modifier ou dissocier ferme les vues ouvertes et annule les actions en attente.',
  'bprofiles.botsDisabledWarning': 'Les nouvelles associations de profils de bots sont désactivées tant que Navigateurs d’agents est sur Partagés. Vous pouvez encore dissocier les bots existants ou passer d’abord sur Isolés.',
  'bprofiles.botsNeedProfile': 'Ajoutez d’abord un profil nommé ci-dessus avant d’associer un bot.',
  'bprofiles.botsEmptyLabel': 'Aucun bot pour le moment',
  'bprofiles.botsEmptyDesc': 'Créez un bot dans Bots pour lui attribuer ici un profil de navigateur dédié.',
  'bprofiles.botUnbound': 'Aucun (isolé)',
  'bprofiles.botUnboundDesc': 'Aucun profil dédié ; utilise un navigateur isolé sauf s’il est privé.',
  'bprofiles.botBoundHosts': 'Hôtes autorisés : {hosts}',
  'bprofiles.botBoundNoHosts': 'Aucun hôte autorisé sur ce profil ; ajoutez-en au moins un ci-dessus pour que ce bot puisse naviguer.',
  'bprofiles.botSelectLabel': 'Profil de navigateur pour {name}',
  'bprofiles.botRemovedName': 'Bot supprimé ({name})',
  'bprofiles.botUnbind': 'Dissocier',
  'field.browserBotProfiles': 'Associations de profils des bots',
};

export const pt = {
  'bprofiles.removeBound': 'Desvincule primeiro os bots deste perfil',
  'bprofiles.hostsTitle': 'Hosts permitidos',
  'bprofiles.hostsListLabel': 'Hosts permitidos para {name}',
  'bprofiles.hostsEmpty': 'Nenhum host permitido ainda. Bots vinculados a este perfil ficam bloqueados até você adicionar um host.',
  'bprofiles.hostsHint': 'Cada domínio também permite seus subdomínios (example.com inclui app.example.com). Se precisar, adicione separadamente os hosts de login ou OAuth.',
  'bprofiles.addHostLabel': 'Adicionar host permitido para {name}',
  'bprofiles.addHostBtn': 'Adicionar host',
  'bprofiles.removeHost': 'Remover {host} de {name}',
  'bprofiles.hostBad': 'Informe um nome de host ou endereço IP como example.com sem curingas, esquemas ou caminhos.',
  'bprofiles.hostsMax': 'Um perfil pode listar no máximo {n} hosts permitidos.',
  'bprofiles.botsTitle': 'Vínculos de perfis de bots',
  'bprofiles.botsLede': 'Vincule um bot a um perfil nomeado para que ele abra apenas esse perfil e seus hosts permitidos. Os perfis começam vazios; faça login uma vez com Assumir o controle. Alterar ou desvincular fecha as visualizações abertas e descarta ações na fila.',
  'bprofiles.botsDisabledWarning': 'Novos vínculos de perfis de bots ficam desativados enquanto Navegadores de agentes está em Compartilhados. Ainda é possível desvincular bots existentes ou mudar primeiro para Isolados.',
  'bprofiles.botsNeedProfile': 'Adicione primeiro um perfil nomeado acima antes de vincular um bot.',
  'bprofiles.botsEmptyLabel': 'Ainda não há bots',
  'bprofiles.botsEmptyDesc': 'Crie um bot em Bots para atribuir aqui um perfil de navegador dedicado.',
  'bprofiles.botUnbound': 'Nenhum (isolado)',
  'bprofiles.botUnboundDesc': 'Nenhum perfil dedicado vinculado; usa um navegador isolado, salvo se privado.',
  'bprofiles.botBoundHosts': 'Hosts permitidos: {hosts}',
  'bprofiles.botBoundNoHosts': 'Este perfil ainda não tem hosts permitidos; adicione pelo menos um acima para que este bot possa navegar.',
  'bprofiles.botSelectLabel': 'Perfil do navegador para {name}',
  'bprofiles.botRemovedName': 'Bot removido ({name})',
  'bprofiles.botUnbind': 'Desvincular',
  'field.browserBotProfiles': 'Vínculos de perfis de bots',
};
