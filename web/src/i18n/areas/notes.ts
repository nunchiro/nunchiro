// Ticket 990 slice h (scorecard L12): the merge card's "Learned in this task" and Settings > Notes (notes/, features/notes.tsx).
declare module '../index' {
  interface AreaKeys {
    'field.notes': true;
    'searchWords.notes': true;
    'notes.title': true;
    'notes.desc': true;
    'notes.section': true;
    'notes.lede': true;
    'notes.none': true;
    'notes.add': true;
    'notes.form': true;
    'notes.words': true;
    'notes.wordsPh': true;
    'notes.project': true;
    'notes.role': true;
    'notes.rolePh': true;
    'notes.save': true;
    'notes.cancel': true;
    'notes.edit': true;
    'notes.editOf': true;
    'notes.remove': true;
    'notes.removeOf': true;
    'notes.removeAsk': true;
    'notes.pill.project': true;
    'notes.pill.role': true;
    'notes.pill.me': true;
    'notes.missing': true;
    'notes.cites': true;
    'notes.you': true;
    'notes.scope.label': true;
    'notes.scope.project': true;
    'notes.scope.projectArea': true;
    'notes.scope.role': true;
    'notes.scope.me': true;
    'notes.merge.title': true;
    'notes.merge.reviewed': true;
    'notes.merge.verified': true;
    'notes.merge.manual': true;
    'notes.merge.reviewedBy': true;
    'notes.merge.learned': true;
    'notes.merge.from': true;
    'notes.merge.drop': true;
    'notes.merge.undrop': true;
    'notes.merge.keep.one': true;
    'notes.merge.keep.other': true;
    'notes.merge.merge': true;
    'notes.merge.only': true;
    'notes.merge.notYet': true;
    'notes.merge.why': true;
    'notes.merge.whyPh': true;
    'notes.merge.nothingSaved': true;
    'notes.err.gone': true;
    'notes.err.answered': true;
    'notes.err.twoWeeks': true;
    'notes.err.waits': true;
    'notes.err.unknown': true;
    'notes.merge.noJudge': true;
    'notes.merge.hostGone': true;
    'notes.merge.onCard': true;
    'lessons.title.one': true;
    'lessons.title.other': true;
    'lessons.nth': true;
    'lessons.thisWeek': true;
    'lessons.done': true;
    'lessons.allAnswered': true;
    'lessons.more.one': true;
    'lessons.more.other': true;
    'lessons.note.open': true;
    'lessons.note.settled': true;
    'lessons.note.remove': true;
    'lessons.source': true;
    'lessons.why': true;
    'lessons.whyOf': true;
    'lessons.noEvidence': true;
    'lessons.happened': true;
    'lessons.ifKept': true;
    'lessons.ifNot': true;
    'lessons.outside.web': true;
    'lessons.outside.mail': true;
    'lessons.outside.tool': true;
    'lessons.outside.not_known': true;
    'lessons.gone': true;
    'lessons.full': true;
    'lessons.room': true;
    'lessons.keep': true;
    'lessons.keepOf': true;
    'lessons.notKeep': true;
    'lessons.notKeepOf': true;
    'lessons.kept': true;
    'lessons.notKept': true;
    'lessons.undo': true;
    'lessons.undoOf': true;
    'lessons.noteStays': true;
    'lessons.seeNotes': true;
    'lessons.close': true;
    'lessons.said.kept': true;
    'lessons.said.notKept': true;
    'lessons.said.left': true;
    'lessons.said.all': true;
    'lessons.said.undone': true;
    'lessons.said.closed': true;
    'notes.err.changed': true;
    'notes.err.open': true;
  }
}

export const en = {
  "field.notes": "Notes",
  "searchWords.notes": "notes, lessons, learned, memory, merge card",
  "notes.title": "Notes",
  "notes.desc": "Lessons your agents read: the ones you kept on a card and the ones you wrote.",
  "notes.section": "Notes your agents read",
  "notes.lede": "You can edit or remove each line. A bot reads three kinds of notes: for its project, for its role, and about you.",
  "notes.none": "No notes yet. A note is a lesson you accepted on a card; agents never add one by themselves.",
  "notes.add": "Add a note",
  "notes.form": "Note",
  "notes.words": "Note text",
  "notes.wordsPh": "One line an agent should know",
  "notes.project": "Project",
  "notes.role": "Role",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "Save",
  "notes.cancel": "Cancel",
  "notes.edit": "Edit",
  "notes.editOf": "Edit note: {text}",
  "notes.remove": "Remove",
  "notes.removeOf": "Remove note: {text}",
  "notes.removeAsk": "Remove this note?",
  "notes.pill.project": "Project",
  "notes.pill.role": "Role",
  "notes.pill.me": "Me",
  "notes.missing": "The file named in this note is missing. Is the note still true?",
  "notes.cites": "cites {file}",
  "notes.you": "you wrote this",
  "notes.scope.label": "Where the note applies",
  "notes.scope.project": "This project",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "{role} everywhere",
  "notes.scope.me": "About me",
  "notes.merge.title": "Merge {title} into the project?",
  "notes.merge.reviewed": "reviewed at {rev}",
  "notes.merge.verified": "verified at {rev}",
  "notes.merge.manual": "Not reviewed. Not verified. {rev}",
  "notes.merge.reviewedBy": "reviewed at {rev} by {name}",
  "notes.merge.learned": "Learned in this task · {count}",
  "notes.merge.from": "from {name}",
  "notes.merge.drop": "Do not keep: {text}",
  "notes.merge.undrop": "Keep after all: {text}",
  "notes.merge.keep.one": "Merge and keep {n} note",
  "notes.merge.keep.other": "Merge and keep {n} notes",
  "notes.merge.merge": "Merge",
  "notes.merge.only": "Merge only",
  "notes.merge.notYet": "Not yet",
  "notes.merge.why": "Why not yet (optional)",
  "notes.merge.whyPh": "Why not yet? (optional, Enter sends)",
  "notes.merge.nothingSaved": "Nothing is saved from a branch you drop",
  "notes.err.gone": "This lesson no longer waits.",
  "notes.err.answered": "This lesson was already answered.",
  "notes.err.twoWeeks": "Both folders have lessons of a week, and the older ones have answers that can still be undone. Close them first.",
  "notes.err.waits": "Not kept, the lesson still waits: {reason}.",
  "notes.err.unknown": "It is not known whether this was saved. Look at the notes.",
  "notes.merge.noJudge": "Your merge rule does not ask here, but no test command is set for this project, so this merge still asks you. Set one in Settings > Projects, on the page of the project, under Lead and rules (Test command).",
  "notes.merge.hostGone": "Your merge rule does not ask here, but this project's remote on a host is gone, so this merge asks you: its way into main was a pull request.",
  "notes.merge.onCard": "Merge from its card in Decisions",
  "lessons.title.one": "{n} lesson for {project}",
  "lessons.title.other": "{n} lessons for {project}",
  "lessons.nth": "Lesson {n}, task {task}",
  "lessons.thisWeek": "This week",
  "lessons.done": "{n} of {total} done",
  "lessons.allAnswered": "All answered",
  "lessons.more.one": "{n} more waits",
  "lessons.more.other": "{n} more wait",
  "lessons.note.open": "Agents may use kept lessons in later tasks. Unanswered lessons wait and are not used.",
  "lessons.note.settled": "Undo works until you close this card.",
  "lessons.note.remove": "Later, remove a kept lesson in Notes.",
  "lessons.source": "Task {task} · {date}",
  "lessons.why": "Why?",
  "lessons.whyOf": "Why? Lesson {n}, task {task}",
  "lessons.noEvidence": "The agent gave no evidence.",
  "lessons.happened": "What happened",
  "lessons.ifKept": "If you keep it",
  "lessons.ifNot": "If you do not",
  "lessons.outside.web": "The agent read a web page.",
  "lessons.outside.mail": "The agent read an email.",
  "lessons.outside.tool": "The agent read content from an outside tool.",
  "lessons.outside.not_known": "It is not known if the agent read outside content.",
  "lessons.gone": "This file is gone: {file}. Agents do not get the lesson while it is gone.",
  "lessons.full": "The list is full. Agents cannot add a new lesson until you answer more.",
  "lessons.room": "The list has room again.",
  "lessons.keep": "Keep",
  "lessons.keepOf": "Keep lesson {n}, task {task}",
  "lessons.notKeep": "Do not keep",
  "lessons.notKeepOf": "Do not keep lesson {n}, task {task}",
  "lessons.kept": "Kept",
  "lessons.notKept": "Not kept",
  "lessons.undo": "Undo",
  "lessons.undoOf": "Undo lesson {n}, task {task}",
  "lessons.noteStays": "Undo leaves the note in Notes: it was there before, or it was used or changed since.",
  "lessons.seeNotes": "See kept lessons",
  "lessons.close": "Close",
  "lessons.said.kept": "Kept.",
  "lessons.said.notKept": "Not kept.",
  "lessons.said.left": "{n} left.",
  "lessons.said.all": "All answered.",
  "lessons.said.undone": "Undone. The lesson waits again.",
  "lessons.said.closed": "Card closed.",
  "notes.err.changed": "This changed since it was shown. Look at it again.",
  "notes.err.open": "A lesson still waits for its answer.",
};

export const ko = {
  "field.notes": "노트",
  "searchWords.notes": "노트, 교훈, 배운 것, 기억, 병합 카드",
  "notes.title": "노트",
  "notes.desc": "에이전트가 읽는 교훈: 카드에서 남긴 것과 직접 쓴 것입니다.",
  "notes.section": "에이전트가 읽는 노트",
  "notes.lede": "줄마다 편집하거나 제거할 수 있습니다. 팀원(설정 > 배정)은 자기 프로젝트, 자기 역할, 나에 대한 노트를 읽습니다.",
  "notes.none": "아직 노트가 없습니다. 노트는 카드에서 받아들인 교훈이며, 에이전트가 스스로 추가하지 않습니다.",
  "notes.add": "노트 추가",
  "notes.form": "노트",
  "notes.words": "내용",
  "notes.wordsPh": "에이전트가 알아야 할 한 줄",
  "notes.project": "프로젝트",
  "notes.role": "역할",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "저장",
  "notes.cancel": "취소",
  "notes.edit": "편집",
  "notes.editOf": "노트 편집: {text}",
  "notes.remove": "제거",
  "notes.removeOf": "노트 제거: {text}",
  "notes.removeAsk": "이 노트를 제거하시겠습니까?",
  "notes.pill.project": "프로젝트",
  "notes.pill.role": "역할",
  "notes.pill.me": "나",
  "notes.missing": "이 노트가 가리키는 파일이 없습니다. 노트가 아직 맞나요?",
  "notes.cites": "{file} 참조",
  "notes.you": "직접 씀",
  "notes.scope.label": "노트가 적용되는 곳",
  "notes.scope.project": "이 프로젝트",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "모든 곳의 {role}",
  "notes.scope.me": "나에 대해",
  "notes.merge.title": "{title}을(를) 프로젝트에 병합하시겠습니까?",
  "notes.merge.reviewed": "{rev}에서 검토됨",
  "notes.merge.verified": "{rev}에서 검증됨",
  "notes.merge.manual": "검토 및 검증되지 않음. {rev}",
  "notes.merge.reviewedBy": "{rev}에서 {name}이(가) 검토함",
  "notes.merge.learned": "이 작업에서 배운 것 · {count}",
  "notes.merge.from": "{name}에게서",
  "notes.merge.drop": "남기지 않기: {text}",
  "notes.merge.undrop": "다시 남기기: {text}",
  "notes.merge.keep.one": "병합하고 노트 {n}개 남기기",
  "notes.merge.keep.other": "병합하고 노트 {n}개 남기기",
  "notes.merge.merge": "병합",
  "notes.merge.only": "병합만",
  "notes.merge.notYet": "미루기",
  "notes.merge.why": "미루는 이유 (선택)",
  "notes.merge.whyPh": "왜 미루나요? (선택, Enter로 보내기)",
  "notes.merge.nothingSaved": "버린 브랜치에서는 아무것도 저장되지 않습니다",
  "notes.err.gone": "이 교훈은 더 이상 대기 중이 아닙니다.",
  "notes.err.waits": "저장되지 않았고 교훈은 아직 대기 중입니다: {reason}.",
  "notes.err.unknown": "저장되었는지 알 수 없습니다. 노트를 확인하세요.",
  "notes.merge.noJudge": "병합 규칙은 여기서 묻지 않지만, 이 프로젝트에 테스트 명령이 설정되어 있지 않아 이 병합은 여전히 나에게 묻습니다. 설정 > 프로젝트에서 이 프로젝트의 페이지를 열고 “테스트 명령”을 설정하세요.",
  "notes.merge.hostGone": "“main에 병합: 나에게 묻기”가 꺼져 있지만 이 프로젝트의 호스트 원격이 사라져 이 병합은 나에게 묻습니다. main으로 들어가는 경로가 풀 리퀘스트였기 때문입니다.",
  "notes.merge.onCard": "결정의 카드에서 병합하세요",
};

export const ja = {
  "field.notes": "ノート",
  "searchWords.notes": "ノート, 教訓, 学んだこと, 記憶, マージカード",
  "notes.title": "ノート",
  "notes.desc": "エージェントが読む教訓：カードで残したものと自分で書いたものです。",
  "notes.section": "エージェントが読むノート",
  "notes.lede": "各行は編集・削除できます。チームメイト（設定 > 割り当て）は、自分のプロジェクト、自分のロール、あなたについての 3 種類のノートを読みます。",
  "notes.none": "まだノートはありません。ノートはカードで受け入れた教訓で、エージェントが自分で追加することはありません。",
  "notes.add": "ノートを追加",
  "notes.form": "ノート",
  "notes.words": "内容",
  "notes.wordsPh": "エージェントが知っておくべき一行",
  "notes.project": "プロジェクト",
  "notes.role": "ロール",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "保存",
  "notes.cancel": "キャンセル",
  "notes.edit": "編集",
  "notes.editOf": "ノートを編集：{text}",
  "notes.remove": "削除",
  "notes.removeOf": "ノートを削除：{text}",
  "notes.removeAsk": "このノートを削除しますか？",
  "notes.pill.project": "プロジェクト",
  "notes.pill.role": "ロール",
  "notes.pill.me": "自分",
  "notes.missing": "このノートが参照するファイルがありません。ノートの内容はまだ正しいですか？",
  "notes.cites": "{file} を参照",
  "notes.you": "あなたが書いたもの",
  "notes.scope.label": "ノートの適用先",
  "notes.scope.project": "このプロジェクト",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "すべての場所の {role}",
  "notes.scope.me": "自分について",
  "notes.merge.title": "{title} をプロジェクトにマージしますか？",
  "notes.merge.reviewed": "{rev} でレビュー済み",
  "notes.merge.verified": "{rev} で検証済み",
  "notes.merge.manual": "未レビュー、未検証。{rev}",
  "notes.merge.reviewedBy": "{rev} で {name} がレビュー",
  "notes.merge.learned": "このタスクで学んだこと · {count}",
  "notes.merge.from": "{name} から",
  "notes.merge.drop": "残さない：{text}",
  "notes.merge.undrop": "やはり残す：{text}",
  "notes.merge.keep.one": "マージしてノートを {n} 件残す",
  "notes.merge.keep.other": "マージしてノートを {n} 件残す",
  "notes.merge.merge": "マージ",
  "notes.merge.only": "マージのみ",
  "notes.merge.notYet": "保留",
  "notes.merge.why": "保留の理由（任意）",
  "notes.merge.whyPh": "保留の理由は？（任意、Enter で送信）",
  "notes.merge.nothingSaved": "破棄したブランチからは何も保存されません",
  "notes.err.gone": "この教訓はもう待機していません。",
  "notes.err.waits": "保存されませんでした。教訓はまだ待機中です：{reason}。",
  "notes.err.unknown": "保存されたかどうか分かりません。ノートを確認してください。",
  "notes.merge.noJudge": "マージのルールではここで確認しませんが、このプロジェクトにはテストコマンドが設定されていないため、このマージでは引き続き確認します。設定 > プロジェクトでこのプロジェクトのページを開き、「テストコマンド」を設定してください。",
  "notes.merge.hostGone": "「main へ：毎回確認」はオフですが、このプロジェクトのホスト上のリモートがなくなっているため、このマージでは確認します。main への取り込み方法はプルリクエストでした。",
  "notes.merge.onCard": "「判断」のカードからマージしてください",
};

export const zhHans = {
  "field.notes": "笔记",
  "searchWords.notes": "笔记, 经验, 学到的, 记忆, 合并卡片",
  "notes.title": "笔记",
  "notes.desc": "代理读取的经验：你在卡片上保留的和你自己写的。",
  "notes.section": "代理读取的笔记",
  "notes.lede": "每一行都可以编辑或移除。队友（设置 > 分配）会读取其项目、其角色以及关于你的笔记。",
  "notes.none": "还没有笔记。笔记是你在卡片上接受的经验；代理从不自行添加。",
  "notes.add": "添加笔记",
  "notes.form": "笔记",
  "notes.words": "笔记内容",
  "notes.wordsPh": "代理应该知道的一句话",
  "notes.project": "项目",
  "notes.role": "角色",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "保存",
  "notes.cancel": "取消",
  "notes.edit": "编辑",
  "notes.editOf": "编辑笔记：{text}",
  "notes.remove": "移除",
  "notes.removeOf": "移除笔记：{text}",
  "notes.removeAsk": "移除这条笔记？",
  "notes.pill.project": "项目",
  "notes.pill.role": "角色",
  "notes.pill.me": "我",
  "notes.missing": "此笔记提到的文件已不存在。这条笔记还成立吗？",
  "notes.cites": "引用 {file}",
  "notes.you": "你写的",
  "notes.scope.label": "笔记适用范围",
  "notes.scope.project": "此项目",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "各处的 {role}",
  "notes.scope.me": "关于我",
  "notes.merge.title": "将 {title} 合并到项目中？",
  "notes.merge.reviewed": "已在 {rev} 审查",
  "notes.merge.verified": "已在 {rev} 验证",
  "notes.merge.manual": "未经审查，未经验证。{rev}",
  "notes.merge.reviewedBy": "{name} 已在 {rev} 审查",
  "notes.merge.learned": "在此任务中学到的 · {count}",
  "notes.merge.from": "来自 {name}",
  "notes.merge.drop": "不保留：{text}",
  "notes.merge.undrop": "仍然保留：{text}",
  "notes.merge.keep.one": "合并并保留 {n} 条笔记",
  "notes.merge.keep.other": "合并并保留 {n} 条笔记",
  "notes.merge.merge": "合并",
  "notes.merge.only": "仅合并",
  "notes.merge.notYet": "暂不",
  "notes.merge.why": "暂不的原因（可选）",
  "notes.merge.whyPh": "为何暂不？（可选，按 Enter 发送）",
  "notes.merge.nothingSaved": "你丢弃的分支不会保存任何内容",
  "notes.err.gone": "这条经验已不再等待。",
  "notes.err.waits": "未保存，这条经验仍在等待：{reason}。",
  "notes.err.unknown": "无法确定是否已保存。请查看笔记。",
  "notes.merge.noJudge": "你的合并规则在此处不询问，但此项目未设置测试命令，因此这次合并仍会询问你。请在设置 > 项目中打开此项目的页面，设置“测试命令”。",
  "notes.merge.hostGone": "“合并到 main：问我”已关闭，但此项目在主机上的远程已不存在，因此这次合并仍会询问你：它合入 main 的方式是拉取请求。",
  "notes.merge.onCard": "请在决策小组件的卡片中合并",
};

export const zhHant = {
  "field.notes": "筆記",
  "searchWords.notes": "筆記, 經驗, 學到的, 記憶, 合併卡片",
  "notes.title": "筆記",
  "notes.desc": "代理讀取的經驗：你在卡片上保留的和你自己寫的。",
  "notes.section": "代理讀取的筆記",
  "notes.lede": "每一行都可以編輯或移除。隊友（設定 > 分派）會讀取其專案、其角色以及關於你的筆記。",
  "notes.none": "還沒有筆記。筆記是你在卡片上接受的經驗；代理從不自行新增。",
  "notes.add": "新增筆記",
  "notes.form": "筆記",
  "notes.words": "筆記內容",
  "notes.wordsPh": "代理應知道的一行",
  "notes.project": "專案",
  "notes.role": "角色",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "儲存",
  "notes.cancel": "取消",
  "notes.edit": "編輯",
  "notes.editOf": "編輯筆記：{text}",
  "notes.remove": "移除",
  "notes.removeOf": "移除筆記：{text}",
  "notes.removeAsk": "要移除這則筆記嗎？",
  "notes.pill.project": "專案",
  "notes.pill.role": "角色",
  "notes.pill.me": "我",
  "notes.missing": "此筆記提到的檔案已不存在。這則筆記還正確嗎？",
  "notes.cites": "引用 {file}",
  "notes.you": "你寫的",
  "notes.scope.label": "筆記適用範圍",
  "notes.scope.project": "此專案",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "各處的 {role}",
  "notes.scope.me": "關於我",
  "notes.merge.title": "要將 {title} 合併到專案中嗎？",
  "notes.merge.reviewed": "已在 {rev} 審查",
  "notes.merge.verified": "已在 {rev} 驗證",
  "notes.merge.manual": "未經審查，未經驗證。{rev}",
  "notes.merge.reviewedBy": "{name} 已在 {rev} 審查",
  "notes.merge.learned": "在此任務中學到的 · {count}",
  "notes.merge.from": "來自 {name}",
  "notes.merge.drop": "不保留：{text}",
  "notes.merge.undrop": "仍然保留：{text}",
  "notes.merge.keep.one": "合併並保留 {n} 則筆記",
  "notes.merge.keep.other": "合併並保留 {n} 則筆記",
  "notes.merge.merge": "合併",
  "notes.merge.only": "僅合併",
  "notes.merge.notYet": "暫不",
  "notes.merge.why": "暫不的原因（選填）",
  "notes.merge.whyPh": "為何暫不？（選填，按 Enter 送出）",
  "notes.merge.nothingSaved": "你捨棄的分支不會儲存任何內容",
  "notes.err.gone": "這條經驗已不再等待。",
  "notes.err.waits": "未儲存，這條經驗仍在等待：{reason}。",
  "notes.err.unknown": "無法確定是否已儲存。請查看筆記。",
  "notes.merge.noJudge": "你的合併規則在此處不詢問，但此專案尚未設定測試指令，因此這次合併仍會詢問你。請在設定 > 專案中開啟此專案的頁面，設定「測試指令」。",
  "notes.merge.hostGone": "「合併到 main：詢問我」已關閉，但此專案在主機上的遠端已不存在，因此這次合併會詢問你：它進入 main 的方式是 Pull Request。",
  "notes.merge.onCard": "請在「決策」的卡片上合併",
};

export const es = {
  "field.notes": "Notas",
  "searchWords.notes": "notas, lecciones, aprendido, memoria, tarjeta de fusión",
  "notes.title": "Notas",
  "notes.desc": "Lecciones que leen tus agentes: las que guardaste en una tarjeta y las que escribiste.",
  "notes.section": "Notas que leen tus agentes",
  "notes.lede": "Puedes editar o quitar cada línea. Un compañero (Ajustes > Asignación) lee tres tipos de notas: las de su proyecto, las de su rol y las que tratan de ti.",
  "notes.none": "Aún no hay notas. Una nota es una lección que aceptaste en una tarjeta; los agentes nunca añaden una por su cuenta.",
  "notes.add": "Añadir una nota",
  "notes.form": "Nota",
  "notes.words": "Texto",
  "notes.wordsPh": "Una línea que un agente debería saber",
  "notes.project": "Proyecto",
  "notes.role": "Rol",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "Guardar",
  "notes.cancel": "Cancelar",
  "notes.edit": "Editar",
  "notes.editOf": "Editar nota: {text}",
  "notes.remove": "Quitar",
  "notes.removeOf": "Quitar nota: {text}",
  "notes.removeAsk": "¿Quitar esta nota?",
  "notes.pill.project": "Proyecto",
  "notes.pill.role": "Rol",
  "notes.pill.me": "Yo",
  "notes.missing": "Falta el archivo que cita esta nota. ¿Sigue siendo cierta?",
  "notes.cites": "cita {file}",
  "notes.you": "la escribiste tú",
  "notes.scope.label": "Dónde se aplica la nota",
  "notes.scope.project": "Este proyecto",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "{role} en todas partes",
  "notes.scope.me": "Sobre mí",
  "notes.merge.title": "¿Fusionar {title} en el proyecto?",
  "notes.merge.reviewed": "revisado en {rev}",
  "notes.merge.verified": "verificado en {rev}",
  "notes.merge.manual": "Sin revisión ni verificación. {rev}",
  "notes.merge.reviewedBy": "revisado en {rev} por {name}",
  "notes.merge.learned": "Aprendido en esta tarea · {count}",
  "notes.merge.from": "de {name}",
  "notes.merge.drop": "No guardar: {text}",
  "notes.merge.undrop": "Guardar de nuevo: {text}",
  "notes.merge.keep.one": "Fusionar y guardar {n} nota",
  "notes.merge.keep.other": "Fusionar y guardar {n} notas",
  "notes.merge.merge": "Fusionar",
  "notes.merge.only": "Solo fusionar",
  "notes.merge.notYet": "Todavía no",
  "notes.merge.why": "Por qué todavía no (opcional)",
  "notes.merge.whyPh": "¿Por qué todavía no? (opcional, Enter envía)",
  "notes.merge.nothingSaved": "No se guarda nada de una rama que descartas",
  "notes.err.gone": "Esta lección ya no está en espera.",
  "notes.err.waits": "No se guardó, la lección sigue en espera: {reason}.",
  "notes.err.unknown": "No se sabe si esto se guardó. Mira las notas.",
  "notes.merge.noJudge": "Tu regla de fusión no pregunta aquí, pero este proyecto no tiene ningún comando de pruebas, así que esta fusión todavía te pregunta. Configura uno en Ajustes > Proyectos, en la página del proyecto (Comando de pruebas).",
  "notes.merge.hostGone": "“Hacia main: pregúntame” está desactivado, pero el remoto en un host de este proyecto ya no está, así que esta fusión te pregunta: su vía hacia main era un pull request.",
  "notes.merge.onCard": "Fusiona desde su tarjeta en Decisiones",
};

export const fr = {
  "field.notes": "Notes",
  "searchWords.notes": "notes, leçons, appris, mémoire, carte de fusion",
  "notes.title": "Notes",
  "notes.desc": "Les leçons que lisent vos agents : celles gardées sur une carte et celles que vous avez écrites.",
  "notes.section": "Notes lues par vos agents",
  "notes.lede": "Chaque ligne peut être modifiée ou retirée. Un coéquipier (Réglages > Affectation) lit trois sortes de notes : celles de son projet, celles de son rôle et celles qui vous concernent.",
  "notes.none": "Aucune note pour l’instant. Une note est une leçon acceptée sur une carte ; les agents n’en ajoutent jamais d’eux-mêmes.",
  "notes.add": "Ajouter une note",
  "notes.form": "Note",
  "notes.words": "Texte de la note",
  "notes.wordsPh": "Une ligne qu’un agent doit savoir",
  "notes.project": "Projet",
  "notes.role": "Rôle",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "Enregistrer",
  "notes.cancel": "Annuler",
  "notes.edit": "Modifier",
  "notes.editOf": "Modifier la note : {text}",
  "notes.remove": "Retirer",
  "notes.removeOf": "Retirer la note : {text}",
  "notes.removeAsk": "Retirer cette note ?",
  "notes.pill.project": "Projet",
  "notes.pill.role": "Rôle",
  "notes.pill.me": "Moi",
  "notes.missing": "Le fichier cité dans cette note n’existe plus. La note est-elle toujours vraie ?",
  "notes.cites": "cite {file}",
  "notes.you": "écrite par vous",
  "notes.scope.label": "Où la note s’applique",
  "notes.scope.project": "Ce projet",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "{role} partout",
  "notes.scope.me": "À mon sujet",
  "notes.merge.title": "Fusionner {title} dans le projet ?",
  "notes.merge.reviewed": "relu à {rev}",
  "notes.merge.verified": "vérifié à {rev}",
  "notes.merge.manual": "Aucune relecture ni vérification. {rev}",
  "notes.merge.reviewedBy": "relu à {rev} par {name}",
  "notes.merge.learned": "Appris dans cette tâche · {count}",
  "notes.merge.from": "de {name}",
  "notes.merge.drop": "Ne pas garder : {text}",
  "notes.merge.undrop": "Garder finalement : {text}",
  "notes.merge.keep.one": "Fusionner et garder {n} note",
  "notes.merge.keep.other": "Fusionner et garder {n} notes",
  "notes.merge.merge": "Fusionner",
  "notes.merge.only": "Fusionner seulement",
  "notes.merge.notYet": "Pas encore",
  "notes.merge.why": "Pourquoi pas encore (facultatif)",
  "notes.merge.whyPh": "Pourquoi pas encore ? (facultatif, Entrée envoie)",
  "notes.merge.nothingSaved": "Rien n’est gardé d’une branche abandonnée",
  "notes.err.gone": "Cette leçon n’attend plus.",
  "notes.err.waits": "Pas gardée, la leçon attend toujours : {reason}.",
  "notes.err.unknown": "On ne sait pas si cela a été enregistré. Regardez les notes.",
  "notes.merge.noJudge": "Votre règle de fusion ne demande rien ici, mais aucune commande de test n’est définie pour ce projet, donc cette fusion vous demande encore confirmation. Définissez-en une dans Réglages > Projets, sur la page du projet (Commande de test).",
  "notes.merge.hostGone": "« Vers main : me demander » est désactivé, mais le dépôt distant de ce projet sur un hôte n’est plus là, donc cette fusion vous demande confirmation : sa voie vers main était une pull request.",
  "notes.merge.onCard": "Fusionnez depuis sa carte dans Décisions",
};

export const pt = {
  "field.notes": "Notas",
  "searchWords.notes": "notas, lições, aprendido, memória, cartão de mesclagem",
  "notes.title": "Notas",
  "notes.desc": "Lições que seus agentes leem: as que você guardou em um cartão e as que escreveu.",
  "notes.section": "Notas que seus agentes leem",
  "notes.lede": "Você pode editar ou remover cada linha. Um colega (Configurações > Alocação) lê três tipos de notas: as do projeto dele, as do papel dele e as que falam de você.",
  "notes.none": "Ainda não há notas. Uma nota é uma lição que você aceitou em um cartão; os agentes nunca adicionam uma por conta própria.",
  "notes.add": "Adicionar uma nota",
  "notes.form": "Nota",
  "notes.words": "Texto da nota",
  "notes.wordsPh": "Uma linha que um agente deveria saber",
  "notes.project": "Projeto",
  "notes.role": "Papel",
  "notes.rolePh": "reviewer, builder…",
  "notes.save": "Salvar",
  "notes.cancel": "Cancelar",
  "notes.edit": "Editar",
  "notes.editOf": "Editar nota: {text}",
  "notes.remove": "Remover",
  "notes.removeOf": "Remover nota: {text}",
  "notes.removeAsk": "Remover esta nota?",
  "notes.pill.project": "Projeto",
  "notes.pill.role": "Papel",
  "notes.pill.me": "Eu",
  "notes.missing": "O arquivo citado nesta nota não existe mais. A nota ainda vale?",
  "notes.cites": "cita {file}",
  "notes.you": "escrita por você",
  "notes.scope.label": "Onde a nota se aplica",
  "notes.scope.project": "Este projeto",
  "notes.scope.projectArea": "{project} · {area}",
  "notes.scope.role": "{role} em todo lugar",
  "notes.scope.me": "Sobre mim",
  "notes.merge.title": "Mesclar {title} no projeto?",
  "notes.merge.reviewed": "revisado em {rev}",
  "notes.merge.verified": "verificado em {rev}",
  "notes.merge.manual": "Sem revisão nem verificação. {rev}",
  "notes.merge.reviewedBy": "revisado em {rev} por {name}",
  "notes.merge.learned": "Aprendido nesta tarefa · {count}",
  "notes.merge.from": "de {name}",
  "notes.merge.drop": "Não guardar: {text}",
  "notes.merge.undrop": "Guardar afinal: {text}",
  "notes.merge.keep.one": "Mesclar e guardar {n} nota",
  "notes.merge.keep.other": "Mesclar e guardar {n} notas",
  "notes.merge.merge": "Mesclar",
  "notes.merge.only": "Só mesclar",
  "notes.merge.notYet": "Ainda não",
  "notes.merge.why": "Por que ainda não (opcional)",
  "notes.merge.whyPh": "Por que ainda não? (opcional, Enter envia)",
  "notes.merge.nothingSaved": "Nada é salvo de um branch que você descarta",
  "notes.err.gone": "Esta lição não espera mais.",
  "notes.err.waits": "Não foi salva, a lição ainda espera: {reason}.",
  "notes.err.unknown": "Não se sabe se isto foi salvo. Veja as notas.",
  "notes.merge.noJudge": "Sua regra de mesclagem não pergunta aqui, mas nenhum comando de teste está definido para este projeto, então esta mesclagem ainda pergunta a você. Defina um em Configurações > Projetos, na página do projeto (Comando de teste).",
  "notes.merge.hostGone": "“No main: perguntar a mim” está desligado, mas o remoto deste projeto em um host não existe mais, então esta mesclagem pergunta a você: o caminho dele para o main era um pull request.",
  "notes.merge.onCard": "Mescle pelo cartão em Decisões",
};
