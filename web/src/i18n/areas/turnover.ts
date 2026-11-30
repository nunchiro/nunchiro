// Coordinator turnover (team/turnover.rs; lead/Turnover.tsx): the quiet line when a fresh session took over, the line
// while the old one writes its note, the failed handoff check's card, and the ⋯ menu's Hand over now. English only for
// now (the other languages fall back to it until their native read).
declare module '../index' {
  interface AreaKeys {
    'turnover.took': true;
    'turnover.tookAnyway': true;
    'turnover.asking': true;
    'turnover.held': true;
    'turnover.showNote': true;
    'turnover.hideNote': true;
    'turnover.noNote': true;
    'turnover.failed': true;
    'turnover.failedMeta': true;
    'turnover.notes': true;
    'turnover.notesNot': true;
    'turnover.notesAgo': true;
    'turnover.notesNow': true;
    'turnover.tasksOne': true;
    'turnover.tasksOther': true;
    'turnover.tasksOk': true;
    'turnover.waits': true;
    'turnover.finish': true;
    'turnover.anyway': true;
    'turnover.handNow': true;
    'turnover.past': true;
    'turnover.keepIt': true;
    'turnover.startFailed': true;
    'turnover.startFailedNote': true;
    'turnover.keepSession': true;
    'turnover.retry': true;
    'turnover.handNote': true;
    'turnover.err.ended': true;
    'turnover.err.noSession': true;
    'turnover.err.stopped': true;
    'turnover.err.notStarted': true;
  }
}

export const en = {
  'turnover.took': 'Turn {n}: a fresh session took over · handoff checked: notes, task list',
  'turnover.tookAnyway': 'Turn {n}: a fresh session took over · started anyway, past the handoff check',
  'turnover.asking': 'Turn {n}: writing the handoff note before a fresh session takes over',
  'turnover.held': 'Turn {n}: handoff checked · Waiting: memory pressure',
  'turnover.showNote': 'Show note',
  'turnover.hideNote': 'Hide note',
  'turnover.noNote': 'No handoff note was written.',
  'turnover.failed': 'Handoff check failed',
  'turnover.failedMeta': 'turn budget reached at {n} · {time}',
  'turnover.notes': 'Notes written',
  'turnover.notesNot': 'Notes not written since the handover was asked',
  'turnover.notesAgo': 'handoff.md · {n} min ago',
  'turnover.notesNow': 'handoff.md · just now',
  'turnover.tasksOne': 'Task list: 1 open task is not in the notes',
  'turnover.tasksOther': 'Task list: {n} open tasks are not in the notes',
  'turnover.tasksOk': 'Task list: every open task is in the notes',
  'turnover.waits': 'The old session is still open and waits. Nothing new starts until you pick.',
  'turnover.finish': 'Ask it to finish the note',
  'turnover.anyway': 'Start anyway',
  'turnover.handNow': 'Hand over now',
  'turnover.past': "{name} is past its turn budget ({n}): it hands over at its next pause",
  'turnover.keepIt': "Keep it",
  'turnover.startFailed': "Handoff checked, but the fresh session could not start: {reason}",
  'turnover.startFailedNote': "This session keeps coordinating. Nothing is asked again until you pick.",
  'turnover.keepSession': "Keep this session",
  'turnover.retry': "Retry",
  'turnover.handNote': 'It writes its handoff note; a fresh session takes over once the note passes the check.',
  'turnover.err.ended': "{name}'s old session ended before the handoff finished, so no fresh session started.",
  'turnover.err.noSession': '{name} has no open session to hand over.',
  'turnover.err.stopped': 'The handover stopped: the old session ended or the core stopped while memory pressure held the fresh session.',
  'turnover.err.notStarted': 'The fresh session did not start, so the old session keeps coordinating.',
};

export const ko = {
  'turnover.took': '턴 {n}: 새 세션이 이어받음 · 인계 확인됨: 노트, 작업 목록',
  'turnover.tookAnyway': '턴 {n}: 새 세션이 이어받음 · 인계 확인을 건너뛰고 그래도 시작함',
  'turnover.asking': '턴 {n}: 새 세션이 이어받기 전에 인계 노트를 쓰는 중',
  'turnover.held': '턴 {n}: 인계 확인됨 · 대기 중: 메모리 부족',
  'turnover.showNote': '노트 보기',
  'turnover.hideNote': '노트 숨기기',
  'turnover.noNote': '인계 노트를 쓰지 않았습니다.',
  'turnover.failed': '인계 확인 실패',
  'turnover.failedMeta': '{n}에서 턴 예산 도달 · {time}',
  'turnover.notes': '노트 작성됨',
  'turnover.notesNot': '인계를 요청한 뒤 노트를 쓰지 않음',
  'turnover.notesAgo': 'handoff.md · {n}분 전',
  'turnover.notesNow': 'handoff.md · 방금',
  'turnover.tasksOne': '작업 목록: 열린 작업 1개가 노트에 없음',
  'turnover.tasksOther': '작업 목록: 열린 작업 {n}개가 노트에 없음',
  'turnover.tasksOk': '작업 목록: 열린 작업이 모두 노트에 있음',
  'turnover.waits': '이전 세션이 아직 열려 있고 기다립니다. 내가 고르기 전에는 새로 시작하지 않습니다.',
  'turnover.finish': '노트를 마치라고 요청',
  'turnover.anyway': '그래도 시작',
  'turnover.handNow': '지금 인계',
  'turnover.past': '{name}이(가) 턴 예산({n})을 넘었습니다: 다음에 멈출 때 인계합니다',
  'turnover.keepIt': '유지',
  'turnover.startFailed': '인계는 확인했지만 새 세션을 시작하지 못했습니다: {reason}',
  'turnover.startFailedNote': '이 세션이 계속 조정합니다. 내가 고르기 전에는 다시 묻지 않습니다.',
  'turnover.keepSession': '이 세션 유지',
  'turnover.retry': '다시 시도',
  'turnover.handNote': '인계 노트를 쓰고, 노트가 확인을 통과하면 새 세션이 이어받습니다.',
  'turnover.err.ended': '인계가 끝나기 전에 {name}의 이전 세션이 끝나 새 세션을 시작하지 않았습니다.',
  'turnover.err.noSession': '{name}에 인계할 열린 세션이 없습니다.',
  'turnover.err.stopped': '인계가 멈췄습니다: 메모리 부족으로 새 세션이 대기하는 동안 이전 세션이 끝나거나 백그라운드 서비스가 멈췄습니다.',
  'turnover.err.notStarted': '새 세션이 시작하지 않아 이전 세션이 계속 조정합니다.',
};

export const ja = {
  'turnover.took': 'ターン {n}：新しいセッションが引き継ぎました · ハンドオフを確認済み：ノート、タスク一覧',
  'turnover.tookAnyway': 'ターン {n}：新しいセッションが引き継ぎました · ハンドオフの確認を通さずに開始',
  'turnover.asking': 'ターン {n}：新しいセッションが引き継ぐ前にハンドオフメモを作成中',
  'turnover.held': 'ターン {n}：ハンドオフを確認済み · 待機中：メモリ不足',
  'turnover.showNote': 'メモを表示',
  'turnover.hideNote': 'メモを隠す',
  'turnover.noNote': 'ハンドオフメモは書かれませんでした。',
  'turnover.failed': 'ハンドオフの確認に失敗しました',
  'turnover.failedMeta': '{n} でターン予算に到達 · {time}',
  'turnover.notes': 'ノートを作成済み',
  'turnover.notesNot': '引き継ぎを依頼してからノートは書かれていません',
  'turnover.notesAgo': 'handoff.md · {n} 分前',
  'turnover.notesNow': 'handoff.md · たった今',
  'turnover.tasksOne': 'タスク一覧：未完了のタスク 1 件がノートにありません',
  'turnover.tasksOther': 'タスク一覧：未完了のタスク {n} 件がノートにありません',
  'turnover.tasksOk': 'タスク一覧：未完了のタスクはすべてノートにあります',
  'turnover.waits': '古いセッションは開いたまま待機しています。選ぶまで新しいものは始まりません。',
  'turnover.finish': 'メモの完成を依頼',
  'turnover.anyway': 'そのまま開始',
  'turnover.handNow': '今すぐ引き継ぐ',
  'turnover.past': '{name} はターン予算（{n}）を超えました：次の休止時に引き継ぎます',
  'turnover.keepIt': 'そのままにする',
  'turnover.startFailed': 'ハンドオフは確認済みですが、新しいセッションを開始できませんでした：{reason}',
  'turnover.startFailedNote': 'このセッションがコーディネートを続けます。選ぶまで再び確認されることはありません。',
  'turnover.keepSession': 'このセッションを保持',
  'turnover.retry': '再試行',
  'turnover.handNote': 'ハンドオフメモを書き、メモが確認に通ると新しいセッションが引き継ぎます。',
  'turnover.err.ended': 'ハンドオフが終わる前に {name} の古いセッションが終了したため、新しいセッションは開始しませんでした。',
  'turnover.err.noSession': '{name} には引き継ぐ開いたセッションがありません。',
  'turnover.err.stopped': '引き継ぎが止まりました：メモリ不足で新しいセッションが保留されている間に、古いセッションが終了したかコアが停止しました。',
  'turnover.err.notStarted': '新しいセッションが開始しなかったため、古いセッションがコーディネートを続けます。',
};

export const zhHans = {
  'turnover.took': '第 {n} 轮：新会话已接手 · 交接已检查：笔记、任务列表',
  'turnover.tookAnyway': '第 {n} 轮：新会话已接手 · 跳过交接检查仍然启动',
  'turnover.asking': '第 {n} 轮：新会话接手前正在写交接说明',
  'turnover.held': '第 {n} 轮：交接已检查 · 等待中：内存压力',
  'turnover.showNote': '显示说明',
  'turnover.hideNote': '隐藏说明',
  'turnover.noNote': '没有写交接说明。',
  'turnover.failed': '交接检查失败',
  'turnover.failedMeta': '在第 {n} 轮达到轮次预算 · {time}',
  'turnover.notes': '已写笔记',
  'turnover.notesNot': '自请求交接以来没有写笔记',
  'turnover.notesAgo': 'handoff.md · {n} 分钟前',
  'turnover.notesNow': 'handoff.md · 刚刚',
  'turnover.tasksOne': '任务列表：有 1 个未完成任务不在笔记中',
  'turnover.tasksOther': '任务列表：有 {n} 个未完成任务不在笔记中',
  'turnover.tasksOk': '任务列表：每个未完成任务都在笔记中',
  'turnover.waits': '旧会话仍然开着并在等待。在你选择之前不会启动新的会话。',
  'turnover.finish': '让它写完说明',
  'turnover.anyway': '仍然启动',
  'turnover.handNow': '立即交接',
  'turnover.past': '{name} 已超过轮次预算 ({n})：它会在下次暂停时交接',
  'turnover.keepIt': '保留它',
  'turnover.startFailed': '交接已检查，但新会话无法启动：{reason}',
  'turnover.startFailedNote': '此会话继续协调。在你选择之前不会再询问。',
  'turnover.keepSession': '保留此会话',
  'turnover.retry': '重试',
  'turnover.handNote': '它会写交接说明；说明通过检查后由新会话接手。',
  'turnover.err.ended': '{name} 的旧会话在交接完成前结束了，因此没有启动新会话。',
  'turnover.err.noSession': '{name} 没有可交接的打开会话。',
  'turnover.err.stopped': '交接已停止：在内存压力暂缓新会话期间，旧会话已结束或后台服务已停止。',
  'turnover.err.notStarted': '新会话没有启动，因此旧会话继续协调。',
};

export const zhHant = {
  'turnover.took': '第 {n} 輪：新的工作階段已接手 · 交接已檢查：筆記、任務清單',
  'turnover.tookAnyway': '第 {n} 輪：新的工作階段已接手 · 略過交接檢查仍啟動',
  'turnover.asking': '第 {n} 輪：正在寫交接筆記，之後由新的工作階段接手',
  'turnover.held': '第 {n} 輪：交接已檢查 · 等待中：記憶體吃緊',
  'turnover.showNote': '顯示筆記',
  'turnover.hideNote': '隱藏筆記',
  'turnover.noNote': '沒有寫交接筆記。',
  'turnover.failed': '交接檢查未通過',
  'turnover.failedMeta': '在第 {n} 輪達到輪數預算 · {time}',
  'turnover.notes': '筆記已寫好',
  'turnover.notesNot': '要求交接後尚未寫筆記',
  'turnover.notesAgo': 'handoff.md · {n} 分鐘前',
  'turnover.notesNow': 'handoff.md · 剛剛',
  'turnover.tasksOne': '任務清單：有 1 項未完成的任務不在筆記中',
  'turnover.tasksOther': '任務清單：有 {n} 項未完成的任務不在筆記中',
  'turnover.tasksOk': '任務清單：每項未完成的任務都在筆記中',
  'turnover.waits': '舊的工作階段仍開著並在等待。你選擇之前不會啟動任何新的東西。',
  'turnover.finish': '請它完成筆記',
  'turnover.anyway': '仍要啟動',
  'turnover.handNow': '立即交接',
  'turnover.past': '{name} 已超過輪數預算（{n}）：會在下次暫停時交接',
  'turnover.keepIt': '保留',
  'turnover.startFailed': '交接已檢查，但新的工作階段無法啟動：{reason}',
  'turnover.startFailedNote': '此工作階段會繼續協調。你選擇之前不會再詢問。',
  'turnover.keepSession': '保留此工作階段',
  'turnover.retry': '重試',
  'turnover.handNote': '它會寫交接筆記；筆記通過檢查後，由新的工作階段接手。',
  'turnover.err.ended': '{name} 的舊工作階段在交接完成前就結束了，因此沒有啟動新的工作階段。',
  'turnover.err.noSession': '{name} 沒有可交接的開啟中工作階段。',
  'turnover.err.stopped': '交接已停止：記憶體吃緊使新工作階段暫緩期間，舊工作階段結束或背景服務停止了。',
  'turnover.err.notStarted': '新的工作階段沒有啟動，因此由舊的工作階段繼續協調。',
};

export const es = {
  'turnover.took': 'Turno {n}: una sesión nueva tomó el relevo · traspaso comprobado: notas, lista de tareas',
  'turnover.tookAnyway': 'Turno {n}: una sesión nueva tomó el relevo · iniciada de todos modos, sin pasar la comprobación del traspaso',
  'turnover.asking': 'Turno {n}: escribiendo la nota de traspaso antes de que una sesión nueva tome el relevo',
  'turnover.held': 'Turno {n}: traspaso comprobado · En espera: presión de memoria',
  'turnover.showNote': 'Mostrar nota',
  'turnover.hideNote': 'Ocultar nota',
  'turnover.noNote': 'No se escribió ninguna nota de traspaso.',
  'turnover.failed': 'Falló la comprobación del traspaso',
  'turnover.failedMeta': 'presupuesto de turnos alcanzado en {n} · {time}',
  'turnover.notes': 'Notas escritas',
  'turnover.notesNot': 'No se han escrito notas desde que se pidió el traspaso',
  'turnover.notesAgo': 'handoff.md · hace {n} min',
  'turnover.notesNow': 'handoff.md · justo ahora',
  'turnover.tasksOne': 'Lista de tareas: 1 tarea abierta no está en las notas',
  'turnover.tasksOther': 'Lista de tareas: {n} tareas abiertas no están en las notas',
  'turnover.tasksOk': 'Lista de tareas: todas las tareas abiertas están en las notas',
  'turnover.waits': 'La sesión anterior sigue abierta y espera. No empieza nada nuevo hasta que elijas.',
  'turnover.finish': 'Pedirle que termine la nota',
  'turnover.anyway': 'Iniciar de todos modos',
  'turnover.handNow': 'Traspasar ahora',
  'turnover.past': '{name} superó su presupuesto de turnos ({n}): hace el traspaso en su próxima pausa',
  'turnover.keepIt': 'Conservarla',
  'turnover.startFailed': 'Traspaso comprobado, pero la sesión nueva no pudo iniciarse: {reason}',
  'turnover.startFailedNote': 'Esta sesión sigue coordinando. No se vuelve a preguntar nada hasta que elijas.',
  'turnover.keepSession': 'Conservar esta sesión',
  'turnover.retry': 'Reintentar',
  'turnover.handNote': 'Escribe su nota de traspaso; una sesión nueva toma el relevo cuando la nota pasa la comprobación.',
  'turnover.err.ended': 'La sesión anterior de {name} terminó antes de completarse el traspaso, así que no se inició ninguna sesión nueva.',
  'turnover.err.noSession': '{name} no tiene ninguna sesión abierta que traspasar.',
  'turnover.err.stopped': 'El traspaso se detuvo: la sesión anterior terminó o el núcleo se detuvo mientras la presión de memoria retenía la sesión nueva.',
  'turnover.err.notStarted': 'La sesión nueva no se inició, así que la sesión anterior sigue coordinando.',
};

export const fr = {
  'turnover.took': 'Tour {n} : une nouvelle session a pris le relais · transfert vérifié : notes, liste des tâches',
  'turnover.tookAnyway': 'Tour {n} : une nouvelle session a pris le relais · démarrée quand même, sans la vérification du transfert',
  'turnover.asking': 'Tour {n} : rédaction de la note de transfert avant qu’une nouvelle session prenne le relais',
  'turnover.held': 'Tour {n} : transfert vérifié · En attente : mémoire saturée',
  'turnover.showNote': 'Afficher la note',
  'turnover.hideNote': 'Masquer la note',
  'turnover.noNote': 'Aucune note de transfert n’a été écrite.',
  'turnover.failed': 'Échec de la vérification du transfert',
  'turnover.failedMeta': 'budget de tours atteint à {n} · {time}',
  'turnover.notes': 'Notes écrites',
  'turnover.notesNot': 'Notes non écrites depuis la demande de transfert',
  'turnover.notesAgo': 'handoff.md · il y a {n} min',
  'turnover.notesNow': 'handoff.md · à l’instant',
  'turnover.tasksOne': 'Liste des tâches : 1 tâche ouverte n’est pas dans les notes',
  'turnover.tasksOther': 'Liste des tâches : {n} tâches ouvertes ne sont pas dans les notes',
  'turnover.tasksOk': 'Liste des tâches : chaque tâche ouverte est dans les notes',
  'turnover.waits': 'L’ancienne session est toujours ouverte et attend. Rien de nouveau ne démarre avant votre choix.',
  'turnover.finish': 'Lui demander de finir la note',
  'turnover.anyway': 'Démarrer quand même',
  'turnover.handNow': 'Passer le relais maintenant',
  'turnover.past': '{name} a dépassé son budget de tours ({n}) : il passe le relais à sa prochaine pause',
  'turnover.keepIt': 'La garder',
  'turnover.startFailed': 'Transfert vérifié, mais la nouvelle session n’a pas pu démarrer : {reason}',
  'turnover.startFailedNote': 'Cette session continue de coordonner. Rien n’est redemandé avant votre choix.',
  'turnover.keepSession': 'Garder cette session',
  'turnover.retry': 'Réessayer',
  'turnover.handNote': 'Il écrit sa note de transfert ; une nouvelle session prend le relais une fois la note vérifiée.',
  'turnover.err.ended': 'L’ancienne session de {name} s’est terminée avant la fin du transfert, aucune nouvelle session n’a donc démarré.',
  'turnover.err.noSession': '{name} n’a aucune session ouverte à transférer.',
  'turnover.err.stopped': 'Le transfert s’est arrêté : l’ancienne session s’est terminée ou le cœur s’est arrêté pendant que la saturation de la mémoire retenait la nouvelle session.',
  'turnover.err.notStarted': 'La nouvelle session n’a pas démarré, l’ancienne session continue donc de coordonner.',
};

export const pt = {
  'turnover.took': 'Turno {n}: uma sessão nova assumiu · transferência verificada: notas, lista de tarefas',
  'turnover.tookAnyway': 'Turno {n}: uma sessão nova assumiu · iniciada mesmo assim, passando pela verificação da transferência',
  'turnover.asking': 'Turno {n}: escrevendo a nota de transferência antes de uma sessão nova assumir',
  'turnover.held': 'Turno {n}: transferência verificada · Esperando: memória sob pressão',
  'turnover.showNote': 'Mostrar nota',
  'turnover.hideNote': 'Ocultar nota',
  'turnover.noNote': 'Nenhuma nota de transferência foi escrita.',
  'turnover.failed': 'A verificação da transferência falhou',
  'turnover.failedMeta': 'orçamento de turnos atingido em {n} · {time}',
  'turnover.notes': 'Notas escritas',
  'turnover.notesNot': 'Notas não escritas desde que a transferência foi pedida',
  'turnover.notesAgo': 'handoff.md · há {n} min',
  'turnover.notesNow': 'handoff.md · agora mesmo',
  'turnover.tasksOne': 'Lista de tarefas: 1 tarefa aberta não está nas notas',
  'turnover.tasksOther': 'Lista de tarefas: {n} tarefas abertas não estão nas notas',
  'turnover.tasksOk': 'Lista de tarefas: todas as tarefas abertas estão nas notas',
  'turnover.waits': 'A sessão antiga continua aberta e espera. Nada novo começa até você escolher.',
  'turnover.finish': 'Pedir para terminar a nota',
  'turnover.anyway': 'Iniciar mesmo assim',
  'turnover.handNow': 'Transferir agora',
  'turnover.past': '{name} passou do orçamento de turnos ({n}): faz a transferência na próxima pausa',
  'turnover.keepIt': 'Manter',
  'turnover.startFailed': 'Transferência verificada, mas a sessão nova não pôde iniciar: {reason}',
  'turnover.startFailedNote': 'Esta sessão continua coordenando. Nada é perguntado de novo até você escolher.',
  'turnover.keepSession': 'Manter esta sessão',
  'turnover.retry': 'Tentar novamente',
  'turnover.handNote': 'Ela escreve a nota de transferência; uma sessão nova assume quando a nota passar na verificação.',
  'turnover.err.ended': 'A sessão antiga de {name} terminou antes de a transferência acabar, então nenhuma sessão nova começou.',
  'turnover.err.noSession': '{name} não tem sessão aberta para transferir.',
  'turnover.err.stopped': 'A transferência parou: a sessão antiga terminou ou o núcleo parou enquanto a pressão de memória retinha a sessão nova.',
  'turnover.err.notStarted': 'A sessão nova não iniciou, então a sessão antiga continua coordenando.',
};
