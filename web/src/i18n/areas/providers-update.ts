// Ticket 358, mock #update: a tool's new-version mark and its update row in Settings > Accounts.
declare module '../index' {
  interface AreaKeys {
    'providerUpdate.new': true;
    'providerUpdate.updating': true;
    'providerUpdate.installing': true;
    'providerUpdate.installingAny': true;
    'providerUpdate.failed': true;
    'providerUpdate.failedAny': true;
    'providerUpdate.failedChip': true;
    'providerUpdate.unchanged': true;
    'providerUpdate.unchangedChip': true;
    'providerUpdate.timedOut': true;
    'providerUpdate.startFailed': true;
    'providerUpdate.cancel': true;
    'providerUpdate.retry': true;
    'providerUpdate.progress': true;
    'providerUpdate.runtimeLabel': true;
    'providerUpdate.runtimeInstall': true;
    'providerUpdate.runtimeMeta': true;
    'providerUpdate.runtimeInstalled': true;
    'providerUpdate.runtimeInstalling': true;
    'providerUpdate.runtimeProgress': true;
    'providerUpdate.runtimeFailed': true;
    'providerUpdate.runtimeReplaceCli': true;
    'providerUpdate.alsoOnPath': true;
    'providerUpdate.alsoItem': true;
    'providerUpdate.caskHint': true;
  }
}

export const en = {
  'providerUpdate.new': 'New version {version}',
  'providerUpdate.updating': 'Updating',
  'providerUpdate.installing': 'Installing {version}',
  'providerUpdate.installingAny': 'Installing',
  'providerUpdate.failed': '{version} update failed',
  'providerUpdate.failedAny': 'Update failed',
  'providerUpdate.failedChip': 'Failed',
  'providerUpdate.unchanged': 'Update finished, but the version did not change',
  'providerUpdate.unchangedChip': 'No change',
  'providerUpdate.timedOut': 'Timed out',
  'providerUpdate.startFailed': 'Could not start the update',
  'providerUpdate.cancel': 'Cancel',
  'providerUpdate.retry': 'Retry',
  'providerUpdate.progress': 'Update in progress',
  'providerUpdate.runtimeLabel': 'Runtime',
  'providerUpdate.runtimeInstall': 'Install runtime',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} installed',
  'providerUpdate.runtimeInstalling': 'Installing runtime {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': 'Runtime install failed',
  'providerUpdate.runtimeReplaceCli': 'Installing replaces the current command, requires a new approval, and requires signing in again.',
  'providerUpdate.alsoOnPath': 'Also on PATH: {list} (not used)',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Installed with Homebrew: run brew upgrade --cask {cask}',
};

export const ko = {
  'providerUpdate.new': '새 버전 {version}',
  'providerUpdate.updating': '업데이트 중',
  'providerUpdate.installing': '{version} 설치 중',
  'providerUpdate.installingAny': '설치 중',
  'providerUpdate.failed': '{version} 업데이트 실패',
  'providerUpdate.failedAny': '업데이트 실패',
  'providerUpdate.failedChip': '실패',
  'providerUpdate.unchanged': '업데이트가 끝났지만 버전이 그대로입니다',
  'providerUpdate.unchangedChip': '변경 없음',
  'providerUpdate.timedOut': '시간 초과',
  'providerUpdate.startFailed': '업데이트를 시작하지 못했습니다',
  'providerUpdate.cancel': '취소',
  'providerUpdate.retry': '다시 시도',
  'providerUpdate.progress': '업데이트 진행 중',
  'providerUpdate.runtimeLabel': '런타임',
  'providerUpdate.runtimeInstall': '런타임 설치',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} 설치됨',
  'providerUpdate.runtimeInstalling': '런타임 {version} 설치 중',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': '런타임 설치 실패',
  'providerUpdate.runtimeReplaceCli': '설치하면 현재 명령을 대체하며, 새 승인이 필요하고 다시 로그인해야 합니다.',
  'providerUpdate.alsoOnPath': 'PATH에도 있음: {list} (사용하지 않음)',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Homebrew로 설치됨: brew upgrade --cask {cask} 를 실행하세요',
};

export const ja = {
  'providerUpdate.new': '新しいバージョン {version}',
  'providerUpdate.updating': 'アップデート中',
  'providerUpdate.installing': '{version} をインストール中',
  'providerUpdate.installingAny': 'インストール中',
  'providerUpdate.failed': '{version} のアップデートに失敗',
  'providerUpdate.failedAny': 'アップデートに失敗',
  'providerUpdate.failedChip': '失敗',
  'providerUpdate.unchanged': 'アップデートは完了しましたが、バージョンは変わっていません',
  'providerUpdate.unchangedChip': '変更なし',
  'providerUpdate.timedOut': 'タイムアウト',
  'providerUpdate.startFailed': 'アップデートを開始できませんでした',
  'providerUpdate.cancel': 'キャンセル',
  'providerUpdate.retry': '再試行',
  'providerUpdate.progress': 'アップデート進行中',
  'providerUpdate.runtimeLabel': 'ランタイム',
  'providerUpdate.runtimeInstall': 'ランタイムをインストール',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} インストール済み',
  'providerUpdate.runtimeInstalling': 'ランタイム {version} をインストール中',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': 'ランタイムのインストールに失敗',
  'providerUpdate.runtimeReplaceCli': 'インストールすると現在のコマンドが置き換えられ、新しい承認と再ログインが必要になります。',
  'providerUpdate.alsoOnPath': 'PATH 上の他の候補：{list}（使用されていません）',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Homebrew でインストール済み。brew upgrade --cask {cask} を実行してください',
};

export const zhHans = {
  'providerUpdate.new': '新版本 {version}',
  'providerUpdate.updating': '更新中',
  'providerUpdate.installing': '正在安装 {version}',
  'providerUpdate.installingAny': '正在安装',
  'providerUpdate.failed': '{version} 更新失败',
  'providerUpdate.failedAny': '更新失败',
  'providerUpdate.failedChip': '失败',
  'providerUpdate.unchanged': '更新已完成，但版本没有变化',
  'providerUpdate.unchangedChip': '无变化',
  'providerUpdate.timedOut': '超时',
  'providerUpdate.startFailed': '无法启动更新',
  'providerUpdate.cancel': '取消',
  'providerUpdate.retry': '重试',
  'providerUpdate.progress': '正在更新',
  'providerUpdate.runtimeLabel': '运行时',
  'providerUpdate.runtimeInstall': '安装运行时',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '已安装 {version}',
  'providerUpdate.runtimeInstalling': '正在安装运行时 {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': '运行时安装失败',
  'providerUpdate.runtimeReplaceCli': '安装会替换当前命令，需要重新批准，并需要重新登录。',
  'providerUpdate.alsoOnPath': 'PATH 中还有：{list}（未使用）',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': '通过 Homebrew 安装：请运行 brew upgrade --cask {cask}',
};

export const zhHant = {
  'providerUpdate.new': '新版本 {version}',
  'providerUpdate.updating': '更新中',
  'providerUpdate.installing': '正在安裝 {version}',
  'providerUpdate.installingAny': '正在安裝',
  'providerUpdate.failed': '{version} 更新失敗',
  'providerUpdate.failedAny': '更新失敗',
  'providerUpdate.failedChip': '失敗',
  'providerUpdate.unchanged': '更新已完成，但版本沒有變更',
  'providerUpdate.unchangedChip': '無變更',
  'providerUpdate.timedOut': '逾時',
  'providerUpdate.startFailed': '無法啟動更新',
  'providerUpdate.cancel': '取消',
  'providerUpdate.retry': '重試',
  'providerUpdate.progress': '正在更新',
  'providerUpdate.runtimeLabel': '執行階段',
  'providerUpdate.runtimeInstall': '安裝執行階段',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '已安裝 {version}',
  'providerUpdate.runtimeInstalling': '正在安裝執行階段 {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': '執行階段安裝失敗',
  'providerUpdate.runtimeReplaceCli': '安裝會取代目前的指令，需要重新核准，並需要重新登入。',
  'providerUpdate.alsoOnPath': 'PATH 中還有：{list}（未使用）',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': '透過 Homebrew 安裝：請執行 brew upgrade --cask {cask}',
};

export const es = {
  'providerUpdate.new': 'Nueva versión {version}',
  'providerUpdate.updating': 'Actualizando',
  'providerUpdate.installing': 'Instalando {version}',
  'providerUpdate.installingAny': 'Instalando',
  'providerUpdate.failed': 'Falló la actualización a {version}',
  'providerUpdate.failedAny': 'Falló la actualización',
  'providerUpdate.failedChip': 'Error',
  'providerUpdate.unchanged': 'La actualización terminó, pero la versión no cambió',
  'providerUpdate.unchangedChip': 'Sin cambios',
  'providerUpdate.timedOut': 'Tiempo agotado',
  'providerUpdate.startFailed': 'No se pudo iniciar la actualización',
  'providerUpdate.cancel': 'Cancelar',
  'providerUpdate.retry': 'Reintentar',
  'providerUpdate.progress': 'Actualización en curso',
  'providerUpdate.runtimeLabel': 'Entorno de ejecución',
  'providerUpdate.runtimeInstall': 'Instalar entorno de ejecución',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} instalado',
  'providerUpdate.runtimeInstalling': 'Instalando entorno de ejecución {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': 'Falló la instalación del entorno de ejecución',
  'providerUpdate.runtimeReplaceCli': 'La instalación sustituye el comando actual, requiere una nueva aprobación y obliga a iniciar sesión de nuevo.',
  'providerUpdate.alsoOnPath': 'También en el PATH: {list} (no se usa)',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Instalado con Homebrew: ejecuta brew upgrade --cask {cask}',
};

export const fr = {
  'providerUpdate.new': 'Nouvelle version {version}',
  'providerUpdate.updating': 'Mise à jour',
  'providerUpdate.installing': 'Installation de {version}',
  'providerUpdate.installingAny': 'Installation',
  'providerUpdate.failed': 'Échec de la mise à jour vers {version}',
  'providerUpdate.failedAny': 'Échec de la mise à jour',
  'providerUpdate.failedChip': 'Échec',
  'providerUpdate.unchanged': 'Mise à jour terminée, mais la version n’a pas changé',
  'providerUpdate.unchangedChip': 'Aucun changement',
  'providerUpdate.timedOut': 'Délai dépassé',
  'providerUpdate.startFailed': 'Impossible de lancer la mise à jour',
  'providerUpdate.cancel': 'Annuler',
  'providerUpdate.retry': 'Réessayer',
  'providerUpdate.progress': 'Mise à jour en cours',
  'providerUpdate.runtimeLabel': 'Environnement d’exécution',
  'providerUpdate.runtimeInstall': 'Installer l’environnement d’exécution',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} installé',
  'providerUpdate.runtimeInstalling': 'Installation de l’environnement d’exécution {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': 'Échec de l’installation de l’environnement d’exécution',
  'providerUpdate.runtimeReplaceCli': 'L’installation remplace la commande actuelle, exige une nouvelle approbation et vous oblige à vous reconnecter.',
  'providerUpdate.alsoOnPath': 'Aussi dans le PATH : {list} (non utilisé)',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Installé avec Homebrew : exécutez brew upgrade --cask {cask}',
};

export const pt = {
  'providerUpdate.new': 'Nova versão {version}',
  'providerUpdate.updating': 'Atualizando',
  'providerUpdate.installing': 'Instalando {version}',
  'providerUpdate.installingAny': 'Instalando',
  'providerUpdate.failed': 'Falha ao atualizar para {version}',
  'providerUpdate.failedAny': 'Falha na atualização',
  'providerUpdate.failedChip': 'Falha',
  'providerUpdate.unchanged': 'A atualização terminou, mas a versão não mudou',
  'providerUpdate.unchangedChip': 'Sem alterações',
  'providerUpdate.timedOut': 'Tempo esgotado',
  'providerUpdate.startFailed': 'Não foi possível iniciar a atualização',
  'providerUpdate.cancel': 'Cancelar',
  'providerUpdate.retry': 'Tentar novamente',
  'providerUpdate.progress': 'Atualização em andamento',
  'providerUpdate.runtimeLabel': 'Ambiente de execução',
  'providerUpdate.runtimeInstall': 'Instalar ambiente de execução',
  'providerUpdate.runtimeMeta': '{version} · {size}',
  'providerUpdate.runtimeInstalled': '{version} instalado',
  'providerUpdate.runtimeInstalling': 'Instalando ambiente de execução {version}',
  'providerUpdate.runtimeProgress': '{done} / {total}',
  'providerUpdate.runtimeFailed': 'Falha ao instalar o ambiente de execução',
  'providerUpdate.runtimeReplaceCli': 'A instalação substitui o comando atual, exige uma nova aprovação e obriga a fazer login de novo.',
  'providerUpdate.alsoOnPath': 'Também no PATH: {list} (não usado)',
  'providerUpdate.alsoItem': '{path} {version}',
  'providerUpdate.caskHint': 'Instalado com Homebrew: execute brew upgrade --cask {cask}',
};
