// Ticket 1082: the installed app updates itself from the update folder (Settings > About, the status bar item;
// chrome/rcUpdate.ts, features/about.tsx). English only (owner rule 11-21: the other languages get one pass before the
// public release; a missing key shows English).
declare module '../index' {
  interface AreaKeys {
    'selfUpdate.item': true;
    'selfUpdate.ready': true;
    'selfUpdate.install': true;
    'selfUpdate.yes': true;
    'selfUpdate.working': true;
    'selfUpdate.workingOne': true;
    'selfUpdate.off': true;
    'selfUpdate.folder': true;
    'selfUpdate.folderDesc': true;
    'selfUpdate.failed': true;
    'selfUpdate.waiting': true;
  }
}

export const en = {
  'selfUpdate.item': 'New build {version} ready · Install and restart',
  'selfUpdate.ready': 'New build {version} ready',
  'selfUpdate.install': 'Install and restart',
  'selfUpdate.yes': 'Install',
  'selfUpdate.working': '{n} sessions are working. They keep running during the update.',
  'selfUpdate.workingOne': '1 session is working. It keeps running during the update.',
  'selfUpdate.off': 'Off: no update folder is set.',
  'selfUpdate.folder': 'Update folder',
  'selfUpdate.folderDesc': 'A folder with a built Nunchiro.app and its nunchiro-build.json. Leave it empty to turn updates off.',
  'selfUpdate.failed': 'Install failed: {error}',
  'selfUpdate.waiting': 'Waiting for {n} chats or jobs to finish before the update',
};

export const ko = {
  'selfUpdate.item': '새 빌드 {version} 준비됨 · 설치하고 다시 시작',
  'selfUpdate.ready': '새 빌드 {version} 준비됨',
  'selfUpdate.install': '설치하고 다시 시작',
  'selfUpdate.yes': '설치',
  'selfUpdate.working': '세션 {n}개가 작업 중입니다. 업데이트하는 동안 계속 실행됩니다.',
  'selfUpdate.workingOne': '세션 1개가 작업 중입니다. 업데이트하는 동안 계속 실행됩니다.',
  'selfUpdate.off': '꺼짐: 업데이트 폴더가 정해지지 않았습니다.',
  'selfUpdate.folder': '업데이트 폴더',
  'selfUpdate.folderDesc': '빌드된 Nunchiro.app과 nunchiro-build.json이 있는 폴더입니다. 비워 두면 업데이트가 꺼집니다.',
  'selfUpdate.failed': '설치하지 못함: {error}',
  'selfUpdate.waiting': '업데이트 전에 채팅이나 작업 {n}개가 끝나기를 기다리는 중',
};

export const ja = {
  'selfUpdate.item': '新しいビルド {version} の準備完了 · インストールして再起動',
  'selfUpdate.ready': '新しいビルド {version} の準備完了',
  'selfUpdate.install': 'インストールして再起動',
  'selfUpdate.yes': 'インストール',
  'selfUpdate.working': '{n} 件のセッションが作業中です。アップデート中も実行し続けます。',
  'selfUpdate.workingOne': '1 件のセッションが作業中です。アップデート中も実行し続けます。',
  'selfUpdate.off': 'オフ：アップデートフォルダーが設定されていません。',
  'selfUpdate.folder': 'アップデートフォルダー',
  'selfUpdate.folderDesc': 'ビルド済みの Nunchiro.app と nunchiro-build.json が入ったフォルダー。空欄にするとアップデートはオフになります。',
  'selfUpdate.failed': 'インストールに失敗しました：{error}',
  'selfUpdate.waiting': 'アップデートの前に {n} 件のチャットまたはジョブの完了を待っています',
};

export const zhHans = {
  'selfUpdate.item': '新版本 {version} 已就绪 · 安装并重新启动',
  'selfUpdate.ready': '新版本 {version} 已就绪',
  'selfUpdate.install': '安装并重新启动',
  'selfUpdate.yes': '安装',
  'selfUpdate.working': '{n} 个会话正在工作。更新期间它们会继续运行。',
  'selfUpdate.workingOne': '1 个会话正在工作。更新期间它会继续运行。',
  'selfUpdate.off': '关闭：未设置更新文件夹。',
  'selfUpdate.folder': '更新文件夹',
  'selfUpdate.folderDesc': '包含已构建的 Nunchiro.app 及其 nunchiro-build.json 的文件夹。留空则关闭更新。',
  'selfUpdate.failed': '安装失败：{error}',
  'selfUpdate.waiting': '正在等待 {n} 个聊天或任务完成后再更新',
};

export const zhHant = {
  'selfUpdate.item': '新版本 {version} 已就緒 · 安裝並重新啟動',
  'selfUpdate.ready': '新版本 {version} 已就緒',
  'selfUpdate.install': '安裝並重新啟動',
  'selfUpdate.yes': '安裝',
  'selfUpdate.working': '{n} 個工作階段正在進行中。更新期間它們會繼續執行。',
  'selfUpdate.workingOne': '1 個工作階段正在進行中。更新期間它會繼續執行。',
  'selfUpdate.off': '關閉：未設定更新資料夾。',
  'selfUpdate.folder': '更新資料夾',
  'selfUpdate.folderDesc': '包含已建置的 Nunchiro.app 及其 nunchiro-build.json 的資料夾。留空即關閉更新。',
  'selfUpdate.failed': '安裝失敗：{error}',
  'selfUpdate.waiting': '正在等 {n} 個聊天或工作完成後再更新',
};

export const es = {
  'selfUpdate.item': 'Nueva compilación {version} lista · Instalar y reiniciar',
  'selfUpdate.ready': 'Nueva compilación {version} lista',
  'selfUpdate.install': 'Instalar y reiniciar',
  'selfUpdate.yes': 'Instalar',
  'selfUpdate.working': '{n} sesiones están trabajando. Siguen ejecutándose durante la actualización.',
  'selfUpdate.workingOne': '1 sesión está trabajando. Sigue ejecutándose durante la actualización.',
  'selfUpdate.off': 'Desactivado: no hay carpeta de actualización.',
  'selfUpdate.folder': 'Carpeta de actualización',
  'selfUpdate.folderDesc': 'Una carpeta con un Nunchiro.app compilado y su nunchiro-build.json. Déjala vacía para desactivar las actualizaciones.',
  'selfUpdate.failed': 'La instalación falló: {error}',
  'selfUpdate.waiting': 'Esperando a que terminen {n} chats o trabajos antes de la actualización',
};

export const fr = {
  'selfUpdate.item': 'Nouvelle build {version} prête · Installer et redémarrer',
  'selfUpdate.ready': 'Nouvelle build {version} prête',
  'selfUpdate.install': 'Installer et redémarrer',
  'selfUpdate.yes': 'Installer',
  'selfUpdate.working': '{n} sessions sont au travail. Elles continuent pendant la mise à jour.',
  'selfUpdate.workingOne': '1 session est au travail. Elle continue pendant la mise à jour.',
  'selfUpdate.off': 'Désactivé : aucun dossier de mise à jour n’est défini.',
  'selfUpdate.folder': 'Dossier de mise à jour',
  'selfUpdate.folderDesc': 'Un dossier contenant un Nunchiro.app compilé et son nunchiro-build.json. Laissez vide pour désactiver les mises à jour.',
  'selfUpdate.failed': 'Échec de l’installation : {error}',
  'selfUpdate.waiting': 'En attente de la fin de {n} conversations ou tâches avant la mise à jour',
};

export const pt = {
  'selfUpdate.item': 'Nova build {version} pronta · Instalar e reiniciar',
  'selfUpdate.ready': 'Nova build {version} pronta',
  'selfUpdate.install': 'Instalar e reiniciar',
  'selfUpdate.yes': 'Instalar',
  'selfUpdate.working': '{n} sessões estão trabalhando. Elas continuam executando durante a atualização.',
  'selfUpdate.workingOne': '1 sessão está trabalhando. Ela continua executando durante a atualização.',
  'selfUpdate.off': 'Desligado: nenhuma pasta de atualização definida.',
  'selfUpdate.folder': 'Pasta de atualização',
  'selfUpdate.folderDesc': 'Uma pasta com um Nunchiro.app compilado e o nunchiro-build.json dele. Deixe vazio para desligar as atualizações.',
  'selfUpdate.failed': 'A instalação falhou: {error}',
  'selfUpdate.waiting': 'Esperando {n} conversas ou trabalhos terminarem antes da atualização',
};
