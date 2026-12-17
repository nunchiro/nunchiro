// Tickets 318, 319: the strings the approved Keyboard page (docs/design/settings-1103/final.html) adds.
declare module '../index' {
  interface AreaKeys {
    "settings.kbd.area.chat-composer": true;
    "settings.kbd.cmd.pane.focus": true;
    "settings.kbd.cmd.handoff": true;
    // Ticket 991 A10: palette titles that name what the command acts on (the row menus keep their short words).
    "settings.kbd.cmd.project.pin": true;
    "settings.kbd.cmd.project.rename": true;
    "settings.kbd.cmd.project.remove": true;
    "settings.kbd.cmd.group.move": true;
    "settings.kbd.cmd.group.create": true;
    "settings.kbd.cmd.group.remove": true;
    "settings.kbd.cmd.worktree.copy-path": true;
    "settings.kbd.cmd.worktree.reveal": true;
    "settings.kbd.cmd.worktree.rename": true;
    "settings.kbd.cmd.session.copy-path": true;
    "settings.kbd.cmd.tab.close.right": true;
    "settings.kbd.cmd.tab.close.all": true;
    "settings.kbd.desc.handoff": true;
    "settings.kbd.desc.session.last": true;
    "settings.kbd.pressArrow": true;
    "settings.kbd.resetAll": true;
    "settings.kbd.resetAllDone": true;
    "settings.kbd.prefixDesc": true;
    "settings.kbd.prefixExample": true;
    "settings.kbd.changeBtn": true;
    "settings.kbd.fixedHead": true;
    "settings.kbd.modesTitle": true;
    "settings.kbd.modesDesc": true;
    "settings.kbd.resetAllTitle": true;
    "settings.kbd.resetAllDesc": true;
    "settings.kbd.callout_left": true;
    "settings.kbd.callout_right": true;
    "settings.kbd.callout_pane": true;
    "settings.kbd.callout_path": true;
    "settings.kbd.layoutOnly": true;
    "settings.kbd.drawing": true;
    "settings.kbd.drawingDesc": true;
    // Ticket 1071: English only until ticket 1035.
    "settings.kbd.cmd.zoom.in": true;
    "settings.kbd.cmd.zoom.out": true;
    "settings.kbd.cmd.zoom.reset": true;
    "settings.kbd.matchCount": true;
    "settings.kbd.resetAllNone": true;
    // English only until the translation pass.
    "settings.kbd.then": true;
    "settings.kbd.hintsHead": true;
    "settings.kbd.prefixRow": true;
    "settings.kbd.prefixBoth": true;
    "settings.kbd.prefixTaken": true;
    "settings.kbd.showHints": true;
    "settings.kbd.showHintsDesc": true;
    "settings.kbd.copyHints": true;
    "settings.kbd.copyHintsDesc": true;
    "settings.kbd.legendLetter": true;
    "settings.kbd.legendKind": true;
    "settings.kbd.pvAria": true;
    "settings.kbd.pvAll": true;
    "settings.kbd.pvOnly": true;
    "settings.kbd.pvType": true;
    "settings.kbd.pvHit": true;
    "settings.kbd.pvShowAll": true;
    "settings.kbd.kindGroupLabel": true;
    "settings.kbd.kindGroupFilter": true;
    "settings.kbd.kindChange": true;
    "settings.kbd.kindSwap": true;
    "settings.kbd.prefixKeyBusy": true;
    "settings.kbd.kHint": true;
    "settings.kbd.kKind": true;
    "settings.kbd.mapDesc": true;
    "settings.kbd.area": true;
    "settings.kbd.area_left": true;
    "settings.kbd.area_top": true;
    "settings.kbd.area_right": true;
    "settings.kbd.area_composer": true;
    "settings.kbd.alphabetDesc": true;
  }
}

export const en = {
  "settings.kbd.cmd.project.pin": "Pin or unpin the project",
  "settings.kbd.cmd.project.rename": "Rename the project…",
  "settings.kbd.cmd.project.remove": "Remove the project from the tree…",
  "settings.kbd.cmd.group.move": "Move the project to a group…",
  "settings.kbd.cmd.group.create": "New group with this project…",
  "settings.kbd.cmd.group.remove": "Take the project out of its group",
  "settings.kbd.cmd.worktree.copy-path": "Copy the worktree’s path",
  "settings.kbd.cmd.worktree.reveal": "Reveal the worktree in Finder",
  "settings.kbd.cmd.worktree.rename": "Rename the worktree’s label…",
  "settings.kbd.cmd.session.copy-path": "Copy the session’s folder path",
  "settings.kbd.cmd.tab.close.right": "Close the tabs to the right",
  "settings.kbd.cmd.tab.close.all": "Close all tabs",
  "settings.kbd.area.chat-composer": "Chat composer",
  "settings.kbd.cmd.pane.focus": "Focus the zone beside this one (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "Hand this session to another agent",
  "settings.kbd.desc.handoff": "To Claude · To Codex",
  "settings.kbd.desc.session.last": "For going back and forth between two sessions",
  "settings.kbd.pressArrow": "press an arrow key (the four move together)… (esc cancels)",
  "settings.kbd.resetAll": "Reset all to defaults",
  "settings.kbd.resetAllDone": "Key changes cleared",
  "settings.kbd.prefixDesc": "Press the prefix, release it, then press one more key.",
  "settings.kbd.prefixExample": "For example: {keys} = {title}.",
  "settings.kbd.changeBtn": "Change",
  "settings.kbd.fixedHead": "Fixed keys (cannot be changed)",
  "settings.kbd.modesTitle": "Inside copy mode and pane mode",
  "settings.kbd.modesDesc": "Arrows move, ⇧ swaps, ⌃ resizes, Esc leaves",
  "settings.kbd.resetAllTitle": "Reset all key settings",
  "settings.kbd.resetAllDesc": "Works in any situation. One Undo restores your keys.",
  "settings.kbd.callout_left": "Left icons",
  "settings.kbd.callout_right": "Right icons",
  "settings.kbd.callout_pane": "Panes",
  "settings.kbd.callout_path": "File paths",
  "settings.kbd.layoutOnly": "Shown only when the system does not report your keyboard layout.",
  "settings.kbd.drawing": "Keyboard drawing",
  "settings.kbd.drawingDesc": "Blue dot = hint letter, orange dot = kind key. Press a key to add or remove it.",
  "settings.kbd.cmd.zoom.in": "Zoom in",
  "settings.kbd.cmd.zoom.out": "Zoom out",
  "settings.kbd.cmd.zoom.reset": "Actual size",
  "settings.kbd.matchCount": "{n} of {all}",
  "settings.kbd.resetAllNone": "Nothing is changed",
  "settings.kbd.then": "then",
  "settings.kbd.hintsHead": "Prefix and hints",
  "settings.kbd.prefixRow": "Prefix",
  "settings.kbd.prefixBoth": "Both",
  "settings.kbd.prefixTaken": "Another shortcut already uses that key. Press Change to replace it.",
  "settings.kbd.showHints": "Show hints",
  "settings.kbd.showHintsDesc": "A letter appears on everything you can click. Type it to click there.",
  "settings.kbd.copyHints": "Copy with hints",
  "settings.kbd.copyHintsDesc": "The same letters, but a path or address is copied, not opened.",
  "settings.kbd.legendLetter": "Blue = hint letter",
  "settings.kbd.legendKind": "Orange = kind key",
  "settings.kbd.pvAria": "Hint preview. Type letters to try it.",
  "settings.kbd.pvAll": "All hints",
  "settings.kbd.pvOnly": "{kind} only",
  "settings.kbd.pvType": "Typed: {typed}",
  "settings.kbd.pvHit": "Opened {name}",
  "settings.kbd.pvShowAll": "Show all",
  "settings.kbd.kindGroupLabel": "Starts the label. Type the key, then the number.",
  "settings.kbd.kindGroupFilter": "Hold ⇧ with the key to keep hints on one kind only.",
  "settings.kbd.kindChange": "Change the key for {kind}",
  "settings.kbd.kindSwap": "{a} and {b} swapped keys.",
  "settings.kbd.prefixKeyBusy": "{key} starts the labels for {kind}. Change it in Kind keys.",
  "settings.kbd.kHint": "hint letter",
  "settings.kbd.kKind": "kind key for {kind}",
  "settings.kbd.mapDesc": "Press a key to add or remove it as a hint letter.",
  "settings.kbd.area": "Where a letter appears:",
  "settings.kbd.area_left": "Left",
  "settings.kbd.area_top": "Top",
  "settings.kbd.area_right": "Right",
  "settings.kbd.area_composer": "Composer",
  "settings.kbd.alphabetDesc": "The first letters are used first.",
};

export const ko = {
  "settings.kbd.cmd.project.pin": "프로젝트 고정·고정 해제",
  "settings.kbd.cmd.project.rename": "프로젝트 이름 바꾸기…",
  "settings.kbd.cmd.project.remove": "트리에서 프로젝트 제거…",
  "settings.kbd.cmd.group.move": "프로젝트를 그룹으로 옮기기…",
  "settings.kbd.cmd.group.create": "이 프로젝트로 새 그룹 만들기…",
  "settings.kbd.cmd.group.remove": "프로젝트를 그룹에서 빼기",
  "settings.kbd.cmd.worktree.copy-path": "워크트리 경로 복사",
  "settings.kbd.cmd.worktree.reveal": "Finder에서 워크트리 보기",
  "settings.kbd.cmd.worktree.rename": "워크트리 라벨 이름 바꾸기…",
  "settings.kbd.cmd.session.copy-path": "세션 폴더 경로 복사",
  "settings.kbd.cmd.tab.close.right": "오른쪽 탭 닫기",
  "settings.kbd.cmd.tab.close.all": "탭 모두 닫기",
  "settings.kbd.area.chat-composer": "채팅 입력창",
  "settings.kbd.cmd.pane.focus": "옆 영역에 포커스 (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "이 세션을 다른 에이전트에게 넘기기",
  "settings.kbd.desc.handoff": "Claude에게 · Codex에게",
  "settings.kbd.desc.session.last": "두 세션 사이를 오갈 때",
  "settings.kbd.pressArrow": "방향키를 누르세요(네 개를 함께 변경)… (esc 취소)",
  "settings.kbd.resetAll": "모두 기본값으로 되돌리기",
  "settings.kbd.resetAllDone": "키 변경을 모두 지웠습니다",
  "settings.kbd.prefixDesc": "접두사 키를 누르고 손을 뗀 다음 키 하나를 더 누르면 동작합니다.",
  "settings.kbd.prefixExample": "예: {keys} = {title}.",
  "settings.kbd.changeBtn": "바꾸기",
  "settings.kbd.fixedHead": "고정 키 (바꿀 수 없음)",
  "settings.kbd.modesTitle": "복사 모드 · 패널 모드 안에서",
  "settings.kbd.modesDesc": "방향키로 이동, ⇧ 교환, ⌃ 크기 조절, Esc 나가기",
  "settings.kbd.resetAllTitle": "키 설정 모두 되돌리기",
  "settings.kbd.resetAllDesc": "어떤 상황에서도 동작합니다. 한 번 되돌리기로 취소할 수 있습니다.",
  "settings.kbd.callout_left": "왼쪽 아이콘",
  "settings.kbd.callout_right": "오른쪽 아이콘",
  "settings.kbd.callout_pane": "패널",
  "settings.kbd.callout_path": "파일 경로",
  "settings.kbd.layoutOnly": "시스템이 키보드 배열을 알려주지 않을 때만 보입니다.",
  "settings.kbd.drawing": "키보드 그림",
  "settings.kbd.drawingDesc": "파란 점 = 힌트 글자, 주황 점 = 종류 키. 키를 누르면 추가하거나 제거합니다.",
  "settings.kbd.cmd.zoom.in": "확대",
  "settings.kbd.cmd.zoom.out": "축소",
  "settings.kbd.cmd.zoom.reset": "실제 크기",
  "settings.kbd.matchCount": "{all}개 중 {n}개",
  "settings.kbd.resetAllNone": "바뀐 항목이 없습니다",
};

export const ja = {
  "settings.kbd.cmd.project.pin": "プロジェクトを固定・固定解除",
  "settings.kbd.cmd.project.rename": "プロジェクト名を変更…",
  "settings.kbd.cmd.project.remove": "ツリーからプロジェクトを外す…",
  "settings.kbd.cmd.group.move": "プロジェクトをグループへ移動…",
  "settings.kbd.cmd.group.create": "このプロジェクトで新しいグループ…",
  "settings.kbd.cmd.group.remove": "プロジェクトをグループから外す",
  "settings.kbd.cmd.worktree.copy-path": "ワークツリーのパスをコピー",
  "settings.kbd.cmd.worktree.reveal": "ワークツリーを Finder で表示",
  "settings.kbd.cmd.worktree.rename": "ワークツリーのラベル名を変更…",
  "settings.kbd.cmd.session.copy-path": "セッションのフォルダーのパスをコピー",
  "settings.kbd.cmd.tab.close.right": "右側のタブを閉じる",
  "settings.kbd.cmd.tab.close.all": "すべてのタブを閉じる",
  "settings.kbd.area.chat-composer": "チャット入力欄",
  "settings.kbd.cmd.pane.focus": "隣のゾーンへ（← → ↑ ↓）",
  "settings.kbd.cmd.handoff": "このセッションを別のエージェントに渡す",
  "settings.kbd.desc.handoff": "Claude へ · Codex へ",
  "settings.kbd.desc.session.last": "2 つのセッションを行き来するときに",
  "settings.kbd.pressArrow": "矢印キーを押してください（4 つまとめて変わります）…（esc でキャンセル）",
  "settings.kbd.resetAll": "すべてデフォルトに戻す",
  "settings.kbd.resetAllDone": "キーの変更をすべてクリアしました",
  "settings.kbd.prefixDesc": "プレフィックスを押して離し、続けてキーをもう一つ押します。",
  "settings.kbd.prefixExample": "例：{keys} = {title}。",
  "settings.kbd.changeBtn": "変更",
  "settings.kbd.fixedHead": "固定キー（変更不可）",
  "settings.kbd.modesTitle": "コピーモードとペインモードの中で",
  "settings.kbd.modesDesc": "矢印で移動、⇧ で入れ替え、⌃ でサイズ変更、Esc で終了",
  "settings.kbd.resetAllTitle": "キー設定をすべて戻す",
  "settings.kbd.resetAllDesc": "どんな状況でも動作します。一度の取り消しで元に戻せます。",
  "settings.kbd.callout_left": "左のアイコン",
  "settings.kbd.callout_right": "右のアイコン",
  "settings.kbd.callout_pane": "ペイン",
  "settings.kbd.callout_path": "ファイルパス",
  "settings.kbd.layoutOnly": "システムがキーボード配列を通知しないときだけ表示されます。",
  "settings.kbd.drawing": "キーボードの図",
  "settings.kbd.drawingDesc": "青い点 = ヒント文字、オレンジの点 = 種類キー。キーを押すと追加・削除します。",
  "settings.kbd.cmd.zoom.in": "ズームイン",
  "settings.kbd.cmd.zoom.out": "ズームアウト",
  "settings.kbd.cmd.zoom.reset": "実際のサイズ",
  "settings.kbd.matchCount": "{all}件中 {n}件",
  "settings.kbd.resetAllNone": "変更された項目はありません",
};

export const zhHans = {
  "settings.kbd.cmd.project.pin": "固定或取消固定项目",
  "settings.kbd.cmd.project.rename": "重命名项目…",
  "settings.kbd.cmd.project.remove": "从树中移除项目…",
  "settings.kbd.cmd.group.move": "将项目移到项目组…",
  "settings.kbd.cmd.group.create": "用此项目新建项目组…",
  "settings.kbd.cmd.group.remove": "将项目移出项目组",
  "settings.kbd.cmd.worktree.copy-path": "复制工作树路径",
  "settings.kbd.cmd.worktree.reveal": "在访达中显示工作树",
  "settings.kbd.cmd.worktree.rename": "重命名工作树标签…",
  "settings.kbd.cmd.session.copy-path": "复制会话文件夹路径",
  "settings.kbd.cmd.tab.close.right": "关闭右侧选项卡",
  "settings.kbd.cmd.tab.close.all": "关闭所有选项卡",
  "settings.kbd.area.chat-composer": "聊天输入框",
  "settings.kbd.cmd.pane.focus": "聚焦相邻的区域 (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "将此会话交给另一个代理",
  "settings.kbd.desc.handoff": "交给 Claude · 交给 Codex",
  "settings.kbd.desc.session.last": "用于在两个会话之间来回切换",
  "settings.kbd.pressArrow": "请按方向键（四个一起更改）…（esc 取消）",
  "settings.kbd.resetAll": "全部恢复默认",
  "settings.kbd.resetAllDone": "已清除所有按键更改",
  "settings.kbd.prefixDesc": "按下前缀后松开，再按一个键。",
  "settings.kbd.prefixExample": "例如：{keys} = {title}。",
  "settings.kbd.changeBtn": "更改",
  "settings.kbd.fixedHead": "固定按键（不可更改）",
  "settings.kbd.modesTitle": "在复制模式和面板模式中",
  "settings.kbd.modesDesc": "方向键移动，⇧ 交换，⌃ 调整大小，Esc 退出",
  "settings.kbd.resetAllTitle": "重置所有按键设置",
  "settings.kbd.resetAllDesc": "任何情况下都有效。撤销一次即可恢复。",
  "settings.kbd.callout_left": "左侧图标",
  "settings.kbd.callout_right": "右侧图标",
  "settings.kbd.callout_pane": "面板",
  "settings.kbd.callout_path": "文件路径",
  "settings.kbd.layoutOnly": "仅在系统未提供键盘布局时显示。",
  "settings.kbd.drawing": "键盘图",
  "settings.kbd.drawingDesc": "蓝点 = 提示字母，橙点 = 类别键。按键可添加或移除。",
  "settings.kbd.cmd.zoom.in": "放大",
  "settings.kbd.cmd.zoom.out": "缩小",
  "settings.kbd.cmd.zoom.reset": "实际大小",
  "settings.kbd.matchCount": "{n} / {all}",
  "settings.kbd.resetAllNone": "没有更改的项目",
};

export const zhHant = {
  "settings.kbd.cmd.project.pin": "釘選或取消釘選專案",
  "settings.kbd.cmd.project.rename": "重新命名專案…",
  "settings.kbd.cmd.project.remove": "從樹狀清單移除專案…",
  "settings.kbd.cmd.group.move": "將專案移到專案群組…",
  "settings.kbd.cmd.group.create": "用此專案新增專案群組…",
  "settings.kbd.cmd.group.remove": "將專案移出專案群組",
  "settings.kbd.cmd.worktree.copy-path": "複製工作樹路徑",
  "settings.kbd.cmd.worktree.reveal": "在 Finder 中顯示工作樹",
  "settings.kbd.cmd.worktree.rename": "重新命名工作樹標籤…",
  "settings.kbd.cmd.session.copy-path": "複製工作階段資料夾路徑",
  "settings.kbd.cmd.tab.close.right": "關閉右側選項卡",
  "settings.kbd.cmd.tab.close.all": "關閉所有選項卡",
  "settings.kbd.area.chat-composer": "聊天輸入框",
  "settings.kbd.cmd.pane.focus": "移到旁邊的區域（← → ↑ ↓）",
  "settings.kbd.cmd.handoff": "將此工作階段交給另一個代理",
  "settings.kbd.desc.handoff": "交給 Claude · 交給 Codex",
  "settings.kbd.desc.session.last": "用於在兩個工作階段之間來回切換",
  "settings.kbd.pressArrow": "請按方向鍵（四個一起變更）…（按 Esc 取消）",
  "settings.kbd.resetAll": "全部重置為預設值",
  "settings.kbd.resetAllDone": "已清除所有按鍵變更",
  "settings.kbd.prefixDesc": "按下前綴後放開，再按一個鍵。",
  "settings.kbd.prefixExample": "例如：{keys} = {title}。",
  "settings.kbd.changeBtn": "變更",
  "settings.kbd.fixedHead": "固定按鍵（不可變更）",
  "settings.kbd.modesTitle": "在複製模式和面板模式中",
  "settings.kbd.modesDesc": "方向鍵移動，⇧ 交換，⌃ 調整大小，Esc 離開",
  "settings.kbd.resetAllTitle": "重置所有按鍵設定",
  "settings.kbd.resetAllDesc": "任何情況下都有效。按一次「復原」即可還原你的按鍵。",
  "settings.kbd.callout_left": "左側圖示",
  "settings.kbd.callout_right": "右側圖示",
  "settings.kbd.callout_pane": "面板",
  "settings.kbd.callout_path": "檔案路徑",
  "settings.kbd.layoutOnly": "僅在系統未提供鍵盤配置時顯示。",
  "settings.kbd.drawing": "鍵盤圖",
  "settings.kbd.drawingDesc": "藍點 = 提示字母，橘點 = 類別鍵。按鍵可加入或移除。",
  "settings.kbd.cmd.zoom.in": "放大",
  "settings.kbd.cmd.zoom.out": "縮小",
  "settings.kbd.cmd.zoom.reset": "實際大小",
  "settings.kbd.matchCount": "{n} / {all}",
  "settings.kbd.resetAllNone": "沒有變更的項目",
};

export const es = {
  "settings.kbd.cmd.project.pin": "Fijar o dejar de fijar el proyecto",
  "settings.kbd.cmd.project.rename": "Renombrar el proyecto…",
  "settings.kbd.cmd.project.remove": "Quitar el proyecto del árbol…",
  "settings.kbd.cmd.group.move": "Mover el proyecto a un grupo…",
  "settings.kbd.cmd.group.create": "Nuevo grupo con este proyecto…",
  "settings.kbd.cmd.group.remove": "Sacar el proyecto de su grupo",
  "settings.kbd.cmd.worktree.copy-path": "Copiar la ruta del árbol de trabajo",
  "settings.kbd.cmd.worktree.reveal": "Mostrar el árbol de trabajo en Finder",
  "settings.kbd.cmd.worktree.rename": "Cambiar la etiqueta del árbol de trabajo…",
  "settings.kbd.cmd.session.copy-path": "Copiar la ruta de la carpeta de la sesión",
  "settings.kbd.cmd.tab.close.right": "Cerrar las pestañas de la derecha",
  "settings.kbd.cmd.tab.close.all": "Cerrar todas las pestañas",
  "settings.kbd.area.chat-composer": "Campo de escritura del chat",
  "settings.kbd.cmd.pane.focus": "Ir al panel contiguo (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "Pasar esta sesión a otro agente",
  "settings.kbd.desc.handoff": "A Claude · A Codex",
  "settings.kbd.desc.session.last": "Para ir y venir entre dos sesiones",
  "settings.kbd.pressArrow": "pulsa una flecha (las cuatro cambian juntas)… (Esc cancela)",
  "settings.kbd.resetAll": "Restablecer todo",
  "settings.kbd.resetAllDone": "Cambios de teclas borrados",
  "settings.kbd.prefixDesc": "Pulsa el prefijo, suéltalo y pulsa una tecla más.",
  "settings.kbd.prefixExample": "Por ejemplo: {keys} = {title}.",
  "settings.kbd.changeBtn": "Cambiar",
  "settings.kbd.fixedHead": "Teclas fijas (no se pueden cambiar)",
  "settings.kbd.modesTitle": "Dentro del modo copia y el modo panel",
  "settings.kbd.modesDesc": "Las flechas mueven, ⇧ intercambia, ⌃ cambia el tamaño, Esc sale",
  "settings.kbd.resetAllTitle": "Restablecer todas las teclas",
  "settings.kbd.resetAllDesc": "Funciona en cualquier situación. Un Deshacer recupera tus teclas.",
  "settings.kbd.callout_left": "Iconos izquierdos",
  "settings.kbd.callout_right": "Iconos derechos",
  "settings.kbd.callout_pane": "Paneles",
  "settings.kbd.callout_path": "Rutas de archivo",
  "settings.kbd.layoutOnly": "Solo aparece cuando el sistema no informa de la distribución del teclado.",
  "settings.kbd.drawing": "Dibujo del teclado",
  "settings.kbd.drawingDesc": "Punto azul = letra de pista, punto naranja = tecla de tipo. Pulsa una tecla para añadirla o quitarla.",
  "settings.kbd.cmd.zoom.in": "Ampliar",
  "settings.kbd.cmd.zoom.out": "Reducir",
  "settings.kbd.cmd.zoom.reset": "Tamaño real",
  "settings.kbd.matchCount": "{n} de {all}",
  "settings.kbd.resetAllNone": "No hay cambios",
};

export const fr = {
  "settings.kbd.cmd.project.pin": "Épingler ou désépingler le projet",
  "settings.kbd.cmd.project.rename": "Renommer le projet…",
  "settings.kbd.cmd.project.remove": "Retirer le projet de l’arborescence…",
  "settings.kbd.cmd.group.move": "Déplacer le projet dans un groupe…",
  "settings.kbd.cmd.group.create": "Nouveau groupe avec ce projet…",
  "settings.kbd.cmd.group.remove": "Sortir le projet de son groupe",
  "settings.kbd.cmd.worktree.copy-path": "Copier le chemin de l’arbre de travail",
  "settings.kbd.cmd.worktree.reveal": "Afficher l’arbre de travail dans le Finder",
  "settings.kbd.cmd.worktree.rename": "Renommer l’étiquette de l’arbre de travail…",
  "settings.kbd.cmd.session.copy-path": "Copier le chemin du dossier de la session",
  "settings.kbd.cmd.tab.close.right": "Fermer les onglets à droite",
  "settings.kbd.cmd.tab.close.all": "Fermer tous les onglets",
  "settings.kbd.area.chat-composer": "Zone de saisie de la conversation",
  "settings.kbd.cmd.pane.focus": "Aller au volet voisin (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "Confier cette session à un autre agent",
  "settings.kbd.desc.handoff": "À Claude · À Codex",
  "settings.kbd.desc.session.last": "Pour alterner entre deux sessions",
  "settings.kbd.pressArrow": "appuyez sur une flèche (les quatre changent ensemble)… (échap annule)",
  "settings.kbd.resetAll": "Tout réinitialiser",
  "settings.kbd.resetAllDone": "Changements de touches effacés",
  "settings.kbd.prefixDesc": "Appuyez sur le préfixe, relâchez, puis appuyez sur une autre touche.",
  "settings.kbd.prefixExample": "Par exemple : {keys} = {title}.",
  "settings.kbd.changeBtn": "Changer",
  "settings.kbd.fixedHead": "Touches fixes (non modifiables)",
  "settings.kbd.modesTitle": "Dans le mode copie et le mode volet",
  "settings.kbd.modesDesc": "Flèches pour déplacer, ⇧ échanger, ⌃ redimensionner, Échap sortir",
  "settings.kbd.resetAllTitle": "Réinitialiser toutes les touches",
  "settings.kbd.resetAllDesc": "Fonctionne dans toutes les situations. Une annulation restaure vos touches.",
  "settings.kbd.callout_left": "Icônes de gauche",
  "settings.kbd.callout_right": "Icônes de droite",
  "settings.kbd.callout_pane": "Volets",
  "settings.kbd.callout_path": "Chemins de fichiers",
  "settings.kbd.layoutOnly": "Affiché seulement si le système n’indique pas la disposition du clavier.",
  "settings.kbd.drawing": "Dessin du clavier",
  "settings.kbd.drawingDesc": "Point bleu = lettre d’indice, point orange = touche de type. Appuyez sur une touche pour l’ajouter ou la retirer.",
  "settings.kbd.cmd.zoom.in": "Zoom avant",
  "settings.kbd.cmd.zoom.out": "Zoom arrière",
  "settings.kbd.cmd.zoom.reset": "Taille réelle",
  "settings.kbd.matchCount": "{n} sur {all}",
  "settings.kbd.resetAllNone": "Aucune modification",
};

export const pt = {
  "settings.kbd.cmd.project.pin": "Fixar ou desafixar o projeto",
  "settings.kbd.cmd.project.rename": "Renomear o projeto…",
  "settings.kbd.cmd.project.remove": "Remover o projeto da árvore…",
  "settings.kbd.cmd.group.move": "Mover o projeto para um grupo…",
  "settings.kbd.cmd.group.create": "Novo grupo com este projeto…",
  "settings.kbd.cmd.group.remove": "Tirar o projeto do grupo",
  "settings.kbd.cmd.worktree.copy-path": "Copiar o caminho da árvore de trabalho",
  "settings.kbd.cmd.worktree.reveal": "Mostrar a árvore de trabalho no Finder",
  "settings.kbd.cmd.worktree.rename": "Renomear o rótulo da árvore de trabalho…",
  "settings.kbd.cmd.session.copy-path": "Copiar o caminho da pasta da sessão",
  "settings.kbd.cmd.tab.close.right": "Fechar as abas à direita",
  "settings.kbd.cmd.tab.close.all": "Fechar todas as abas",
  "settings.kbd.area.chat-composer": "Caixa de mensagem",
  "settings.kbd.cmd.pane.focus": "Ir para a zona ao lado (← → ↑ ↓)",
  "settings.kbd.cmd.handoff": "Transferir esta sessão para outro agente",
  "settings.kbd.desc.handoff": "Para o Claude · Para o Codex",
  "settings.kbd.desc.session.last": "Para ir e voltar entre duas sessões",
  "settings.kbd.pressArrow": "pressione uma seta (as quatro mudam juntas)… (esc cancela)",
  "settings.kbd.resetAll": "Redefinir tudo",
  "settings.kbd.resetAllDone": "Alterações de teclas limpas",
  "settings.kbd.prefixDesc": "Pressione o prefixo, solte e pressione mais uma tecla.",
  "settings.kbd.prefixExample": "Por exemplo: {keys} = {title}.",
  "settings.kbd.changeBtn": "Alterar",
  "settings.kbd.fixedHead": "Teclas fixas (não podem ser alteradas)",
  "settings.kbd.modesTitle": "Dentro do modo de cópia e do modo de painel",
  "settings.kbd.modesDesc": "Setas movem, ⇧ troca, ⌃ redimensiona, Esc sai",
  "settings.kbd.resetAllTitle": "Redefinir todas as teclas",
  "settings.kbd.resetAllDesc": "Funciona em qualquer situação. Um Desfazer restaura suas teclas.",
  "settings.kbd.callout_left": "Ícones à esquerda",
  "settings.kbd.callout_right": "Ícones à direita",
  "settings.kbd.callout_pane": "Painéis",
  "settings.kbd.callout_path": "Caminhos de arquivo",
  "settings.kbd.layoutOnly": "Aparece só quando o sistema não informa o layout do teclado.",
  "settings.kbd.drawing": "Desenho do teclado",
  "settings.kbd.drawingDesc": "Ponto azul = letra de dica, ponto laranja = tecla de tipo. Pressione uma tecla para adicionar ou remover.",
  "settings.kbd.cmd.zoom.in": "Ampliar",
  "settings.kbd.cmd.zoom.out": "Reduzir",
  "settings.kbd.cmd.zoom.reset": "Tamanho real",
  "settings.kbd.matchCount": "{n} de {all}",
  "settings.kbd.resetAllNone": "Nada foi alterado",
};
