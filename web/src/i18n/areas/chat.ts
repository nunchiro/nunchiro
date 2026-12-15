// V2.5-25 chat design pass: the working row at the end of the transcript (needs 140 motion). Older chat.* keys stay in the legacy catalogues.
declare module '../index' {
  interface AreaKeys {
    'chat.v25.working': true;
    // CMD-CHAT-01: the line while a compaction runs, and the rule a compaction or /clear leaves in the chat.
    'chat.command.compacting': true;
    'chat.boundary.compacted': true;
    'chat.boundary.compactedCounts': true;
    'chat.boundary.cleared': true;
    'chat.v25.workingFor': true;
    // ticket 212 (needs 178): the row while a decision waits, and the line for a working session with no transcript.
    'chat.v25.waitingForYou': true;
    'chat.noTranscript': true;
    // ticket 294 (needs 213): a first message waits for the agent's startup dialog.
    'chat.held.lead': true;
    // Look 1117 v14 N14-S3-1: a message the core holds behind a permission or question card.
    'chat.held.card': true;
    'chat.held.cancel': true;
    'chat.held.cancelTip': true;
    'chat.held.second': true;
    // Ticket 1056: the true reason a held message waits (English only until ticket 1035).
    'chat.held.working': true;
    'chat.held.behind': true;
    'chat.held.starting': true; // a held message of a Codex seat whose start is not over (English only until ticket 1035)
    // Ticket 1094: a message the agent did not take waits and goes again (English only until ticket 1035).
    'chat.held.retry': true;
    // Ticket 1121: a dropped message the core stopped pasting (English only until ticket 1035).
    'chat.held.stopped': true;
    // Ticket 1191: a message held for a stuck agent (English only until ticket 1035).
    'chat.held.stuck': true;
    'chat.held.stopping': true;
    'chat.held.stopSlow': true;
    'chat.held.switch': true;
    'knock.why.stuck': true;
    // needs 168: the plan strip above the composer.
    'chat.plan.region': true;
    'chat.plan.count': true;
    'chat.plan.done': true;
    'chat.plan.expand': true;
    'chat.plan.collapse': true;
    // ticket 216 (needs 178 B2): the terminal path popover.
    'chat.termPath.hint': true;
    'chat.termPath.open': true;
    'chat.termPath.copy': true;
    'chat.termPath.reveal': true;
    // ticket 581: a chat edit card while its session waits on a permission; ticket 199: the strip's "+N" button.
    'chat.row.waitingApproval': true;
    'chat.row.gitignored': true;
    'chat.row.gitignoredTip': true;
    'chat.strip.next': true;
    // REMOTE-CHAT-01: graceful raw-PTY fallback banner for older remote hosts without structured chat.
    'chat.remote.olderProtocol': true;
    // The knock: another sender's message waits at the session's row (English only until the translation pass).
    'knock.label': true;
    'knock.later': true;
    'knock.more': true;
    'knock.why.typing': true;
    'knock.why.turn': true;
    'knock.why.direct': true;
    'knock.why.terminal_text': true;
    'knock.why.later': true;
    'knock.why.attached': true;
    'knock.now': true;
    'knock.attach': true;
    'knock.laterBtn': true;
    'knock.chip': true;
    'knock.detach': true;
    'knock.from': true;
    'knock.failed': true;
    // Type in terminal: letters typed in an agent's terminal go to the composer unless it is on.
    'direct.on': true;
    'direct.onTip': true;
    'direct.done': true;
    'direct.doneTip': true;
    'direct.line': true;
    'direct.note': true;
    'home.note': true;
    'home.undo': true;
    'knock.putBack': true;
  }
}

export const en = {
  'knock.label': 'Message from {name}, waiting', 'knock.later': 'Message from {name}, later', 'knock.more': '{n} more messages waiting',
  'knock.why.typing': 'Goes in when you pause typing.', 'knock.why.turn': 'Goes in when this turn ends.',
  'knock.why.direct': 'Waiting: you are typing in the terminal.', 'knock.why.terminal_text': 'Waiting: your text is in the terminal.',
  'knock.why.later': 'Later: after your next prompt.', 'knock.why.attached': 'Attached to your next prompt.',
  'knock.now': 'Send now', 'knock.attach': 'Attach to my next prompt', 'knock.laterBtn': 'Later',
  'knock.chip': 'Attached: message from {name}', 'knock.detach': 'Detach the message from {name}', 'knock.from': 'Message from {name}',
  'knock.failed': 'Not changed: {error}',
  'direct.on': 'Type in terminal', 'direct.onTip': 'Type in the agent’s own box; other messages wait until you are done',
  'direct.done': 'Done', 'direct.doneTip': 'Letters go to the composer again',
  'direct.line': 'Typing in terminal. Messages wait until you are done.', 'direct.note': 'Typing goes to the composer.',
  'home.note': 'Your text from the terminal is now in the composer.', 'home.undo': 'Undo',
  'knock.putBack': "Put back. {name}'s message waits on the row again.",
  'chat.held.working': 'Waiting for the agent to finish its turn:', 'chat.held.behind': 'Waiting for earlier messages to go first ({n}):', // ticket 1056
  'chat.held.starting': 'Waiting for the agent to finish starting:',
  'chat.held.retry': 'The agent did not take it yet. It goes again when the agent is ready:', // ticket 1094
  'chat.held.stopped': 'The agent did not take it and it will not be pasted again. Cancel send puts it back in the box:', // ticket 1121
  'chat.held.stuck': 'Not delivered: the agent is stuck. It goes when the agent runs again; Cancel send puts it back in the box:', // ticket 1191
  'chat.held.stopping': 'Stopping the turn. This goes in next.',
  'chat.held.stopSlow': 'The agent has not stopped yet. Your message is kept and goes in when it does.',
  'chat.held.switch': 'Waiting for the model change.',
  'knock.why.stuck': 'Not delivered: the agent is stuck. It goes when the agent runs again.', // ticket 1191
  'chat.held.second': 'One message is already waiting; yours stays in the box.',
  'chat.held.lead': 'Waiting for the agent to be ready:', 'chat.held.card': 'Held until you answer:', 'chat.held.cancel': 'Cancel send', 'chat.held.cancelTip': 'Cancel send: put the words back in the box (Esc)',
  'chat.v25.working': 'Working', 'chat.v25.workingFor': 'Working for {time}',
  'chat.v25.waitingForYou': 'Waiting for you', 'chat.noTranscript': 'no transcript: {reason}',
  'chat.plan.region': 'Plan',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · done',
  'chat.plan.expand': 'Show the plan',
  'chat.plan.collapse': 'Hide the plan',
  'chat.termPath.hint': 'Click for actions, Cmd+click to open',
  'chat.termPath.open': 'Open in Nunchiro',
  'chat.termPath.copy': 'Copy path',
  'chat.termPath.reveal': 'Reveal in Finder',
  'chat.row.waitingApproval': 'waiting for approval',
  'chat.row.gitignored': 'Gitignored',
  'chat.row.gitignoredTip': 'Gitignored — inside the session folder, not tracked by git',
  'chat.strip.next': 'Show the next waiting item',
  'chat.remote.olderProtocol': 'Older Nunchiro on {machine} does not support chat yet. Showing raw terminal.',
  'chat.command.compacting': 'Compacting…', 'chat.boundary.compacted': 'Conversation compacted',
  'chat.boundary.compactedCounts': 'Conversation compacted · {before} → {after}', 'chat.boundary.cleared': 'Conversation cleared',
};
export const ko = {
  'chat.held.second': '이미 보낼 메시지가 하나 기다리는 중입니다. 입력한 내용은 입력창에 남아 있습니다.',
  'chat.held.lead': '에이전트 준비를 기다리는 중:', 'chat.held.card': '답하면 보냅니다:', 'chat.held.cancel': '보내기 취소', 'chat.held.cancelTip': '보내기를 취소하고 입력창으로 되돌립니다 (Esc)',
  'chat.v25.working': '작업 중', 'chat.v25.workingFor': '{time}째 작업 중',
  'chat.v25.waitingForYou': '내 답 대기', 'chat.noTranscript': '대화 기록 없음: {reason}',
  'chat.plan.region': '계획',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · 완료',
  'chat.plan.expand': '계획 펼치기',
  'chat.plan.collapse': '계획 접기',
  'chat.termPath.hint': '클릭하면 동작 선택, Cmd+클릭하면 열기',
  'chat.termPath.open': 'Nunchiro에서 열기',
  'chat.termPath.copy': '경로 복사',
  'chat.termPath.reveal': 'Finder에서 보기',
  'chat.row.waitingApproval': '승인 대기 중',
  'chat.row.gitignored': 'Git 제외됨',
  'chat.row.gitignoredTip': 'Git 제외됨 — 세션 폴더 안에 있지만 git이 추적하지 않습니다',
  'chat.strip.next': '다음 대기 항목 보기',
  'knock.label': '{name}의 메시지, 대기 중',
  'knock.later': '{name}의 메시지, 나중에',
  'knock.more': '대기 중인 메시지 {n}개 더',
  'knock.why.typing': '입력을 멈추면 들어갑니다.',
  'knock.why.turn': '이 턴이 끝나면 들어갑니다.',
  'knock.why.direct': '대기 중: 터미널에 입력하고 있습니다.',
  'knock.why.terminal_text': '대기 중: 내 글이 터미널에 있습니다.',
  'knock.why.later': '나중에: 다음 프롬프트 뒤에.',
  'knock.why.attached': '다음 프롬프트에 붙였습니다.',
  'knock.now': '지금 보내기',
  'knock.attach': '다음 프롬프트에 붙이기',
  'knock.laterBtn': '나중에',
  'knock.chip': '붙임: {name}의 메시지',
  'knock.detach': '{name}의 메시지 떼기',
  'knock.from': '{name}의 메시지',
  'knock.failed': '바뀌지 않음: {error}',
  'direct.on': '터미널에 입력',
  'direct.onTip': '에이전트 자체 입력란에 입력합니다. 다른 메시지는 끝날 때까지 기다립니다',
  'direct.done': '완료',
  'direct.doneTip': '글자가 다시 입력창으로 갑니다',
  'direct.line': '터미널에 입력 중. 끝날 때까지 메시지가 기다립니다.',
  'direct.note': '입력한 글이 입력창으로 갑니다.',
  'home.note': '터미널의 내 글이 이제 입력창에 있습니다.',
  'home.undo': '실행 취소',
  'knock.putBack': '되돌렸습니다. {name}의 메시지가 다시 줄에서 기다립니다.',
  'chat.held.working': '에이전트가 턴을 끝내기를 기다리는 중:',
  'chat.held.behind': '앞의 메시지가 먼저 가기를 기다리는 중({n}):',
  'chat.held.starting': '에이전트 시작이 끝나기를 기다리는 중:',
  'chat.held.retry': '에이전트가 아직 받지 않았습니다. 에이전트가 준비되면 다시 보냅니다:',
  'chat.held.stopped': '에이전트가 받지 않았고 다시 붙여 넣지 않습니다. 보내기 취소를 누르면 입력창으로 돌아옵니다:',
  'chat.held.stuck': '전달되지 않음: 에이전트가 멈췄습니다. 에이전트가 다시 실행되면 전달되며, 보내기 취소를 누르면 입력창으로 돌아옵니다:',
  'knock.why.stuck': '전달되지 않음: 에이전트가 멈췄습니다. 에이전트가 다시 실행되면 전달됩니다.',
  'chat.remote.olderProtocol': '{machine}의 이전 Nunchiro 버전은 아직 채팅을 지원하지 않습니다. 원시 터미널을 표시합니다.',
  'chat.command.compacting': '압축 중…', 'chat.boundary.compacted': '대화가 압축되었습니다',
  'chat.boundary.compactedCounts': '대화가 압축되었습니다 · {before} → {after}', 'chat.boundary.cleared': '대화가 지워졌습니다',
};
export const ja = {
  'chat.held.second': 'すでに 1 件のメッセージが待機中です。入力内容は入力欄に残っています。',
  'chat.held.lead': 'エージェントの準備を待っています：', 'chat.held.card': '回答するまで保留中：', 'chat.held.cancel': '送信を取り消す', 'chat.held.cancelTip': '送信を取り消して、入力欄に戻す（Esc）',
  'chat.v25.working': '作業中', 'chat.v25.workingFor': '作業中 {time}',
  'chat.v25.waitingForYou': 'あなたの対応待ち', 'chat.noTranscript': 'トランスクリプトなし：{reason}',
  'chat.plan.region': 'プラン',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · 完了',
  'chat.plan.expand': 'プランを開く',
  'chat.plan.collapse': 'プランを閉じる',
  'chat.termPath.hint': 'クリックで操作を選択、Cmd+クリックで開く',
  'chat.termPath.open': 'Nunchiro で開く',
  'chat.termPath.copy': 'パスをコピー',
  'chat.termPath.reveal': 'Finder で表示',
  'chat.row.waitingApproval': '承認待ち',
  'chat.row.gitignored': 'Git 除外',
  'chat.row.gitignoredTip': 'Git 除外 — セッションフォルダー内にありますが、git の追跡対象外です',
  'chat.strip.next': '次の待機項目を表示',
  'knock.label': '{name} からのメッセージ、待機中',
  'knock.later': '{name} からのメッセージ、後で',
  'knock.more': 'ほかに {n} 件のメッセージが待機中',
  'knock.why.typing': '入力の手を止めると届きます。',
  'knock.why.turn': 'このターンが終わると届きます。',
  'knock.why.direct': '待機中：ターミナルで入力中です。',
  'knock.why.terminal_text': '待機中：テキストがターミナルにあります。',
  'knock.why.later': '後で：次のプロンプトの後。',
  'knock.why.attached': '次のプロンプトに添付されます。',
  'knock.now': '今すぐ送信',
  'knock.attach': '次のプロンプトに添付',
  'knock.laterBtn': '後で',
  'knock.chip': '添付済み：{name} からのメッセージ',
  'knock.detach': '{name} からのメッセージの添付を解除',
  'knock.from': '{name} からのメッセージ',
  'knock.failed': '変更されませんでした：{error}',
  'direct.on': 'ターミナルで入力',
  'direct.onTip': 'エージェント自身の入力欄に入力します。終わるまでほかのメッセージは待機します',
  'direct.done': '完了',
  'direct.doneTip': '文字は再び入力欄に入ります',
  'direct.line': 'ターミナルで入力中。終わるまでメッセージは待機します。',
  'direct.note': '入力は入力欄に入ります。',
  'home.note': 'ターミナルのテキストが入力欄に移りました。',
  'home.undo': '元に戻す',
  'knock.putBack': '戻しました。{name} のメッセージは再び行で待機しています。',
  'chat.held.working': 'エージェントがターンを終えるのを待っています：',
  'chat.held.behind': '先のメッセージが送られるのを待っています（{n}）：',
  'chat.held.starting': 'エージェントの起動が終わるのを待っています：',
  'chat.held.retry': 'エージェントはまだ受け取っていません。準備ができたら再送します：',
  'chat.held.stopped': 'エージェントは受け取らず、もう貼り付けられません。「送信を取り消す」で入力欄に戻せます：',
  'chat.held.stuck': '未配信：エージェントが停滞しています。エージェントが再び動き出すと配信されます。「送信を取り消す」で入力欄に戻せます：',
  'knock.why.stuck': '未配信：エージェントが停滞しています。エージェントが再び動き出すと配信されます。',
  'chat.remote.olderProtocol': '{machine} の古い Nunchiro はまだチャットに対応していません。元のターミナルを表示しています。',
  'chat.command.compacting': '圧縮中…', 'chat.boundary.compacted': '会話を圧縮しました',
  'chat.boundary.compactedCounts': '会話を圧縮しました · {before} → {after}', 'chat.boundary.cleared': '会話をクリアしました',
};
export const zhHans = {
  'chat.held.second': '已有一条消息在等待发送；你输入的内容保留在输入框中。',
  'chat.held.lead': '正在等待代理就绪：', 'chat.held.card': '回答后发送：', 'chat.held.cancel': '取消发送', 'chat.held.cancelTip': '取消发送，并把内容放回输入框 (Esc)',
  'chat.v25.working': '工作中', 'chat.v25.workingFor': '已工作 {time}',
  'chat.v25.waitingForYou': '等你处理', 'chat.noTranscript': '无对话记录：{reason}',
  'chat.plan.region': '计划',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · 已完成',
  'chat.plan.expand': '展开计划',
  'chat.plan.collapse': '收起计划',
  'chat.termPath.hint': '点击选择操作，Cmd+点击直接打开',
  'chat.termPath.open': '在 Nunchiro 中打开',
  'chat.termPath.copy': '复制路径',
  'chat.termPath.reveal': '在访达中显示',
  'chat.row.waitingApproval': '等待批准',
  'chat.row.gitignored': '已由 Git 忽略',
  'chat.row.gitignoredTip': '已由 Git 忽略 — 位于会话文件夹内，未被 git 跟踪',
  'chat.strip.next': '显示下一个等待项',
  'knock.label': '来自 {name} 的消息，等待中',
  'knock.later': '来自 {name} 的消息，稍后',
  'knock.more': '还有 {n} 条消息在等待',
  'knock.why.typing': '你停止输入时送入。',
  'knock.why.turn': '这一轮结束时送入。',
  'knock.why.direct': '等待中：你正在终端中输入。',
  'knock.why.terminal_text': '等待中：你的文字在终端中。',
  'knock.why.later': '稍后：在你的下一条提示之后。',
  'knock.why.attached': '已附加到你的下一条提示。',
  'knock.now': '立即发送',
  'knock.attach': '附加到我的下一条提示',
  'knock.laterBtn': '稍后',
  'knock.chip': '已附加：来自 {name} 的消息',
  'knock.detach': '取消附加来自 {name} 的消息',
  'knock.from': '来自 {name} 的消息',
  'knock.failed': '未更改：{error}',
  'direct.on': '在终端中输入',
  'direct.onTip': '在代理自己的输入框中输入；其他消息等你完成后再送入',
  'direct.done': '完成',
  'direct.doneTip': '文字重新进入输入框',
  'direct.line': '正在终端中输入。消息等你完成后再送入。',
  'direct.note': '输入的内容进入输入框。',
  'home.note': '你在终端中的文字现在在输入框中。',
  'home.undo': '撤销',
  'knock.putBack': '已放回。{name} 的消息重新在该行等待。',
  'chat.held.working': '等待代理完成这一轮：',
  'chat.held.behind': '等待更早的消息先发送 ({n})：',
  'chat.held.starting': '等待代理完成启动：',
  'chat.held.retry': '代理还没有接收。代理就绪时会再次发送：',
  'chat.held.stopped': '代理没有接收，也不会再次粘贴。“取消发送”会把它放回输入框：',
  'chat.held.stuck': '未送达：代理已停滞。代理再次运行时会送达；“取消发送”会把它放回输入框：',
  'knock.why.stuck': '未送达：代理已停滞。代理再次运行时会送达。',
  'chat.remote.olderProtocol': '{machine} 上的旧版 Nunchiro 尚不支持聊天。正在显示原始终端。',
  'chat.command.compacting': '正在压缩…', 'chat.boundary.compacted': '对话已压缩',
  'chat.boundary.compactedCounts': '对话已压缩 · {before} → {after}', 'chat.boundary.cleared': '对话已清除',
};
export const zhHant = {
  'chat.held.second': '已有一則訊息在等待傳送；你輸入的內容保留在輸入框中。',
  'chat.held.lead': '正在等待代理就緒：', 'chat.held.card': '回答後傳送：', 'chat.held.cancel': '取消傳送', 'chat.held.cancelTip': '取消傳送，並把內容放回輸入框（Esc）',
  'chat.v25.working': '工作中', 'chat.v25.workingFor': '已工作 {time}',
  'chat.v25.waitingForYou': '等你處理', 'chat.noTranscript': '無對話記錄：{reason}',
  'chat.plan.region': '計畫',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · 已完成',
  'chat.plan.expand': '展開計畫',
  'chat.plan.collapse': '收合計畫',
  'chat.termPath.hint': '點按選擇操作，Cmd+點按直接開啟',
  'chat.termPath.open': '在 Nunchiro 中開啟',
  'chat.termPath.copy': '複製路徑',
  'chat.termPath.reveal': '在 Finder 中顯示',
  'chat.row.waitingApproval': '等待核准',
  'chat.row.gitignored': '已由 Git 忽略',
  'chat.row.gitignoredTip': '已由 Git 忽略 — 位於工作階段資料夾內，未被 git 追蹤',
  'chat.strip.next': '顯示下一個等待項目',
  'knock.label': '來自 {name} 的訊息，等待中',
  'knock.later': '來自 {name} 的訊息，稍後',
  'knock.more': '還有 {n} 則訊息在等待',
  'knock.why.typing': '你停止輸入時送入。',
  'knock.why.turn': '這一輪結束時送入。',
  'knock.why.direct': '等待中：你正在終端中輸入。',
  'knock.why.terminal_text': '等待中：你的文字在終端中。',
  'knock.why.later': '稍後：在你的下一個提示詞之後。',
  'knock.why.attached': '已附加到你的下一個提示詞。',
  'knock.now': '立即傳送',
  'knock.attach': '附加到我的下一個提示詞',
  'knock.laterBtn': '稍後',
  'knock.chip': '已附加：來自 {name} 的訊息',
  'knock.detach': '移除附加的 {name} 訊息',
  'knock.from': '來自 {name} 的訊息',
  'knock.failed': '未變更：{error}',
  'direct.on': '在終端中輸入',
  'direct.onTip': '在代理自己的輸入框中輸入；其他訊息會等你完成',
  'direct.done': '完成',
  'direct.doneTip': '文字會再次送到輸入框',
  'direct.line': '正在終端中輸入。訊息會等你完成。',
  'direct.note': '輸入的文字會送到輸入框。',
  'home.note': '你在終端中的文字現在已移到輸入框。',
  'home.undo': '復原',
  'knock.putBack': '已放回。{name} 的訊息再次在列上等待。',
  'chat.held.working': '正在等代理完成這一輪：',
  'chat.held.behind': '正在等較早的訊息先送出（{n}）：',
  'chat.held.starting': '正在等代理完成啟動：',
  'chat.held.retry': '代理還沒接收。代理準備好時會再送一次：',
  'chat.held.stopped': '代理沒有接收，也不會再貼上。「取消傳送」會把它放回輸入框：',
  'chat.held.stuck': '尚未送達：代理已停滯。代理再次執行時會送達；「取消傳送」會把它放回輸入框：',
  'knock.why.stuck': '尚未送達：代理已停滯。代理再次執行時會送達。',
  'chat.remote.olderProtocol': '{machine} 上的舊版 Nunchiro 尚未支援聊天。正在顯示原始終端。',
  'chat.command.compacting': '正在壓縮…', 'chat.boundary.compacted': '對話已壓縮',
  'chat.boundary.compactedCounts': '對話已壓縮 · {before} → {after}', 'chat.boundary.cleared': '對話已清除',
};
export const es = {
  'chat.held.second': 'Ya hay un mensaje en espera; el tuyo se queda en el cuadro.',
  'chat.held.lead': 'Esperando a que el agente esté listo:', 'chat.held.card': 'Retenido hasta que respondas:', 'chat.held.cancel': 'Cancelar el envío', 'chat.held.cancelTip': 'Cancelar el envío y devolver el texto al cuadro (Esc)',
  'chat.v25.working': 'Trabajando', 'chat.v25.workingFor': 'Trabajando desde hace {time}',
  'chat.v25.waitingForYou': 'Esperándote', 'chat.noTranscript': 'sin transcripción: {reason}',
  'chat.plan.region': 'Plan',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · hecho',
  'chat.plan.expand': 'Mostrar el plan',
  'chat.plan.collapse': 'Ocultar el plan',
  'chat.termPath.hint': 'Clic para ver acciones, Cmd+clic para abrir',
  'chat.termPath.open': 'Abrir en Nunchiro',
  'chat.termPath.copy': 'Copiar ruta',
  'chat.termPath.reveal': 'Mostrar en Finder',
  'chat.row.waitingApproval': 'esperando aprobación',
  'chat.row.gitignored': 'Ignorado por git',
  'chat.row.gitignoredTip': 'Ignorado por git — dentro de la carpeta de la sesión, no rastreado por git',
  'chat.strip.next': 'Mostrar el siguiente elemento en espera',
  'knock.label': 'Mensaje de {name}, en espera',
  'knock.later': 'Mensaje de {name}, para más tarde',
  'knock.more': '{n} mensajes más en espera',
  'knock.why.typing': 'Entra cuando dejes de escribir.',
  'knock.why.turn': 'Entra cuando termine este turno.',
  'knock.why.direct': 'En espera: estás escribiendo en el terminal.',
  'knock.why.terminal_text': 'En espera: tu texto está en el terminal.',
  'knock.why.later': 'Más tarde: después de tu próximo mensaje.',
  'knock.why.attached': 'Adjunto a tu próximo mensaje.',
  'knock.now': 'Enviar ahora',
  'knock.attach': 'Adjuntar a mi próximo mensaje',
  'knock.laterBtn': 'Más tarde',
  'knock.chip': 'Adjunto: mensaje de {name}',
  'knock.detach': 'Quitar el mensaje de {name}',
  'knock.from': 'Mensaje de {name}',
  'knock.failed': 'Sin cambios: {error}',
  'direct.on': 'Escribir en el terminal',
  'direct.onTip': 'Escribe en el cuadro propio del agente; los demás mensajes esperan hasta que termines',
  'direct.done': 'Listo',
  'direct.doneTip': 'Las letras vuelven al campo de escritura',
  'direct.line': 'Escribiendo en el terminal. Los mensajes esperan hasta que termines.',
  'direct.note': 'Lo que escribes va al campo de escritura.',
  'home.note': 'Tu texto del terminal está ahora en el campo de escritura.',
  'home.undo': 'Deshacer',
  'knock.putBack': 'Devuelto. El mensaje de {name} vuelve a esperar en la fila.',
  'chat.held.working': 'Esperando a que el agente termine su turno:',
  'chat.held.behind': 'Esperando a que salgan antes los mensajes anteriores ({n}):',
  'chat.held.starting': 'Esperando a que el agente termine de iniciarse:',
  'chat.held.retry': 'El agente aún no lo tomó. Se vuelve a enviar cuando el agente esté listo:',
  'chat.held.stopped': 'El agente no lo tomó y no se volverá a pegar. Cancelar el envío lo devuelve al cuadro:',
  'chat.held.stuck': 'No entregado: el agente está atascado. Se entregará en cuanto el agente se reanude; Cancelar el envío lo devuelve al cuadro:',
  'knock.why.stuck': 'No entregado: el agente está atascado. Se entregará en cuanto el agente se reanude.',
  'chat.remote.olderProtocol': 'La versión anterior de Nunchiro en {machine} aún no admite el chat. Mostrando el terminal sin formato.',
  'chat.command.compacting': 'Compactando…', 'chat.boundary.compacted': 'Conversación compactada',
  'chat.boundary.compactedCounts': 'Conversación compactada · {before} → {after}', 'chat.boundary.cleared': 'Conversación borrada',
};
export const fr = {
  'chat.held.second': 'Un message attend déjà ; le vôtre reste dans la zone de saisie.',
  'chat.held.lead': "En attente que l’agent soit prêt :", 'chat.held.card': 'Retenu jusqu’à votre réponse :', 'chat.held.cancel': "Annuler l’envoi", 'chat.held.cancelTip': "Annuler l’envoi et remettre le texte dans la zone (Échap)",
  'chat.v25.working': 'En cours', 'chat.v25.workingFor': 'En cours depuis {time}',
  'chat.v25.waitingForYou': "En attente de votre réponse", 'chat.noTranscript': 'pas de transcription : {reason}',
  'chat.plan.region': 'Plan',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · terminé',
  'chat.plan.expand': 'Afficher le plan',
  'chat.plan.collapse': 'Masquer le plan',
  'chat.termPath.hint': 'Cliquer pour les actions, Cmd+clic pour ouvrir',
  'chat.termPath.open': 'Ouvrir dans Nunchiro',
  'chat.termPath.copy': 'Copier le chemin',
  'chat.termPath.reveal': 'Afficher dans le Finder',
  'chat.row.waitingApproval': "en attente d’approbation",
  'chat.row.gitignored': 'Ignoré par git',
  'chat.row.gitignoredTip': 'Ignoré par git — dans le dossier de la session, non suivi par git',
  'chat.strip.next': "Afficher l’élément suivant en attente",
  'knock.label': 'Message de {name}, en attente',
  'knock.later': 'Message de {name}, plus tard',
  'knock.more': '{n} autres messages en attente',
  'knock.why.typing': 'S’insère quand vous faites une pause dans la saisie.',
  'knock.why.turn': 'S’insère à la fin de ce tour.',
  'knock.why.direct': 'En attente : vous tapez dans le terminal.',
  'knock.why.terminal_text': 'En attente : votre texte est dans le terminal.',
  'knock.why.later': 'Plus tard : après votre prochain message.',
  'knock.why.attached': 'Joint à votre prochain message.',
  'knock.now': 'Envoyer maintenant',
  'knock.attach': 'Joindre à mon prochain message',
  'knock.laterBtn': 'Plus tard',
  'knock.chip': 'Joint : message de {name}',
  'knock.detach': 'Détacher le message de {name}',
  'knock.from': 'Message de {name}',
  'knock.failed': 'Pas modifié : {error}',
  'direct.on': 'Taper dans le terminal',
  'direct.onTip': 'Tapez dans la zone de l’agent lui-même ; les autres messages attendent que vous ayez fini',
  'direct.done': 'Terminé',
  'direct.doneTip': 'Ce que vous tapez retourne dans la zone de saisie',
  'direct.line': 'Saisie dans le terminal. Les messages attendent que vous ayez fini.',
  'direct.note': 'La saisie va dans la zone de saisie.',
  'home.note': 'Votre texte du terminal est maintenant dans la zone de saisie.',
  'home.undo': 'Annuler',
  'knock.putBack': 'Remis en place. Le message de {name} attend de nouveau sur la ligne.',
  'chat.held.working': 'En attente de la fin du tour de l’agent :',
  'chat.held.behind': 'En attente du passage des messages précédents ({n}) :',
  'chat.held.starting': 'En attente de la fin du démarrage de l’agent :',
  'chat.held.retry': 'L’agent ne l’a pas encore pris. Il repart quand l’agent est prêt :',
  'chat.held.stopped': 'L’agent ne l’a pas pris et il ne sera plus collé. Annuler l’envoi le remet dans la zone :',
  'chat.held.stuck': 'Non remis : l’agent est bloqué. Il sera remis quand l’agent reprendra ; Annuler l’envoi le remet dans la zone :',
  'knock.why.stuck': 'Non remis : l’agent est bloqué. Il sera remis quand l’agent reprendra.',
  'chat.remote.olderProtocol': 'La version antérieure de Nunchiro sur {machine} ne prend pas encore en charge le chat. Affichage du terminal brut.',
  'chat.command.compacting': 'Compactage…', 'chat.boundary.compacted': 'Conversation compactée',
  'chat.boundary.compactedCounts': 'Conversation compactée · {before} → {after}', 'chat.boundary.cleared': 'Conversation effacée',
};
export const pt = {
  'chat.held.second': 'Já há uma mensagem aguardando; a sua fica na caixa.',
  'chat.held.lead': 'Aguardando o agente ficar pronto:', 'chat.held.card': 'Retido até você responder:', 'chat.held.cancel': 'Cancelar envio', 'chat.held.cancelTip': 'Cancelar o envio e devolver o texto à caixa (Esc)',
  'chat.v25.working': 'Trabalhando', 'chat.v25.workingFor': 'Trabalhando há {time}',
  'chat.v25.waitingForYou': 'Aguardando você', 'chat.noTranscript': 'sem transcrição: {reason}',
  'chat.plan.region': 'Plano',
  'chat.plan.count': '{done}/{total} · {step}',
  'chat.plan.done': '{done}/{total} · concluído',
  'chat.plan.expand': 'Mostrar o plano',
  'chat.plan.collapse': 'Ocultar o plano',
  'chat.termPath.hint': 'Clique para ver ações, Cmd+clique para abrir',
  'chat.termPath.open': 'Abrir no Nunchiro',
  'chat.termPath.copy': 'Copiar caminho',
  'chat.termPath.reveal': 'Mostrar no Finder',
  'chat.row.waitingApproval': 'aguardando aprovação',
  'chat.row.gitignored': 'Ignorado pelo git',
  'chat.row.gitignoredTip': 'Ignorado pelo git — dentro da pasta da sessão, não rastreado pelo git',
  'chat.strip.next': 'Mostrar o próximo item em espera',
  'knock.label': 'Mensagem de {name}, esperando',
  'knock.later': 'Mensagem de {name}, mais tarde',
  'knock.more': 'Mais {n} mensagens esperando',
  'knock.why.typing': 'Entra quando você pausar a digitação.',
  'knock.why.turn': 'Entra quando este turno terminar.',
  'knock.why.direct': 'Esperando: você está digitando no terminal.',
  'knock.why.terminal_text': 'Esperando: seu texto está no terminal.',
  'knock.why.later': 'Mais tarde: depois do seu próximo prompt.',
  'knock.why.attached': 'Anexada ao seu próximo prompt.',
  'knock.now': 'Enviar agora',
  'knock.attach': 'Anexar ao meu próximo prompt',
  'knock.laterBtn': 'Mais tarde',
  'knock.chip': 'Anexada: mensagem de {name}',
  'knock.detach': 'Desanexar a mensagem de {name}',
  'knock.from': 'Mensagem de {name}',
  'knock.failed': 'Não alterado: {error}',
  'direct.on': 'Digitar no terminal',
  'direct.onTip': 'Digite na caixa do próprio agente; outras mensagens esperam até você terminar',
  'direct.done': 'Concluído',
  'direct.doneTip': 'As letras voltam para a caixa de mensagem',
  'direct.line': 'Digitando no terminal. As mensagens esperam até você terminar.',
  'direct.note': 'A digitação vai para a caixa de mensagem.',
  'home.note': 'Seu texto do terminal agora está na caixa de mensagem.',
  'home.undo': 'Desfazer',
  'knock.putBack': 'Devolvida. A mensagem de {name} espera na linha de novo.',
  'chat.held.working': 'Esperando o agente terminar o turno:',
  'chat.held.behind': 'Esperando mensagens anteriores irem primeiro ({n}):',
  'chat.held.starting': 'Esperando o agente terminar de iniciar:',
  'chat.held.retry': 'O agente ainda não a recebeu. Ela vai de novo quando o agente estiver pronto:',
  'chat.held.stopped': 'O agente não a recebeu e ela não será colada de novo. Cancelar envio a devolve à caixa:',
  'chat.held.stuck': 'Não entregue: o agente está sem progresso. Ela será entregue quando o agente rodar de novo; Cancelar envio a devolve à caixa:',
  'knock.why.stuck': 'Não entregue: o agente está sem progresso. Ela será entregue quando o agente rodar de novo.',
  'chat.remote.olderProtocol': 'A versão anterior do Nunchiro em {machine} ainda não suporta o chat. Mostrando o terminal bruto.',
  'chat.command.compacting': 'Compactando…', 'chat.boundary.compacted': 'Conversa compactada',
  'chat.boundary.compactedCounts': 'Conversa compactada · {before} → {after}', 'chat.boundary.cleared': 'Conversa limpa',
};
