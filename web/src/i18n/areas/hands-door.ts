// The Mac app request card and the line that points to it (hands/LeaseCard.tsx), the Mac apps list
// (settings/approvals/MacApps.tsx, bots/BotMacApps.tsx), the step card's "do not ask again" (decisions/StepCard.tsx),
// what Pause everything says of Mac apps (chrome/pauseAll.ts) and the Accessibility row (features/macos-perms.tsx).
declare module '../index' {
  interface AreaKeys {
    'hands.ask.title': true;
    'hands.ask.verified': true;
    'hands.ask.system': true;
    'hands.ask.team': true;
    'hands.ask.personal': true;
    'hands.ask.read': true;
    'hands.ask.readOn': true;
    'hands.ask.readOnPersonal': true;
    'hands.ask.readOff': true;
    'hands.ask.limitWhy': true;
    'hands.ask.no': true;
    'hands.ask.local': true;
    'hands.ask.answerOn': true;
    'hands.ask.remote': true;
    'hands.ask.thatMac': true;
    'hands.wait.lease': true;
    'hands.wait.step': true;
    'hands.wait.open': true;
    'hands.ask.limit.careful': true;
    'hands.ask.limit.smooth': true;
    'hands.ask.limit.trusted_app': true;
    'hands.ask.limitWhy.trusted_app': true;
    'hands.ask.yes.careful': true;
    'hands.ask.yes.smooth': true;
    'hands.ask.yes.trusted_app': true;
    'hands.apps.title': true;
    'hands.apps.lede': true;
    'hands.apps.none': true;
    'hands.apps.noBots': true;
    'hands.apps.view': true;
    'hands.apps.byApp': true;
    'hands.apps.byBot': true;
    'hands.apps.addRunning': true;
    'hands.apps.addWhat': true;
    'hands.apps.allListed': true;
    'hands.apps.never': true;
    'hands.apps.careful': true;
    'hands.apps.smooth': true;
    'hands.apps.trusted': true;
    'hands.apps.trustedFull': true;
    'hands.apps.default': true;
    'hands.apps.carefulLimit': true;
    'hands.apps.smoothLimit': true;
    'hands.apps.trustedLimit': true;
    'hands.apps.carefulWhat': true;
    'hands.apps.smoothWhat': true;
    'hands.apps.trustedWhat': true;
    'hands.apps.webCap': true;
    'hands.apps.profileOf': true;
    'hands.apps.read': true;
    'hands.apps.readOf': true;
    'hands.apps.readOn': true;
    'hands.apps.readOff': true;
    'hands.apps.more': true;
    'hands.apps.show': true;
    'hands.apps.hide': true;
    'hands.apps.details': true;
    'hands.apps.button.one': true;
    'hands.apps.button.other': true;
    'hands.apps.remembered': true;
    'hands.apps.noRules': true;
    'hands.apps.forget': true;
    'hands.apps.remove': true;
    'hands.apps.removeApp': true;
    'hands.apps.appRemoved': true;
    'hands.apps.auto': true;
    'hands.apps.autoCapped': true;
    'hands.apps.ask': true;
    'hands.apps.autoWhat': true;
    'hands.apps.askWhat': true;
    'hands.apps.chip': true;
    'hands.apps.botIn': true;
    'hands.apps.botRemove': true;
    'hands.apps.botRemoved': true;
    'hands.apps.botRemovedLive': true;
    'hands.apps.addBot': true;
    'hands.apps.addBotTo': true;
    'hands.apps.addBotWhat': true;
    'hands.apps.addBotNone': true;
    'hands.apps.allowApp': true;
    'hands.apps.addAppTo': true;
    'hands.apps.addAppWhat': true;
    'hands.apps.openApp': true;
    'hands.apps.nAuto': true;
    'hands.apps.nAsk': true;
    'hands.apps.noApps': true;
    'hands.apps.botOff': true;
    'hands.apps.aChat': true;
    'hands.apps.working': true;
    'hands.apps.workingIn': true;
    'hands.apps.steps': true;
    'hands.apps.stop': true;
    'hands.apps.stopIn': true;
    'hands.apps.stopped': true;
    'hands.apps.edit': true;
    'hands.apps.editAll': true;
    'hands.apps.confirm': true;
    'hands.apps.confirmWhy': true;
    'hands.apps.fileSays': true;
    'hands.apps.fileEmpty': true;
    'hands.apps.confirmUse': true;
    'hands.apps.confirmFresh': true;
    'hands.apps.saysBot': true;
    'hands.apps.saysRule': true;
    'hands.apps.saysText': true;
    'hands.apps.noSeal': true;
    'hands.apps.noSealWhy': true;
    'hands.step.remember': true;
    'hands.step.rememberWhat': true;
    'hands.pause.desc': true;
    'hands.pause.done': true;
    'hands.pane.noTimeLimit': true;
    'hands.pause.failed': true;
    'hands.ax.section': true;
    'hands.ax.name': true;
    'hands.ax.desc': true;
    'hands.ax.open': true;
    'hands.ax.hint': true;
    'hands.tcc.title': true;
    'hands.tcc.desc': true;
    'hands.tcc.open': true;
    'hands.tcc.grant.accessibility': true;
    'hands.tcc.grant.automationNotes': true;
    'hands.tcc.grant.automationSystemEvents': true;
    'hands.tcc.grant.calendar': true;
    'hands.tcc.grant.reminders': true;
    'hands.pane.permissions': true;
    'hands.apps.openHands': true;
  }
}

export const en = {
  'hands.ask.title': '{who} wants to control {app}',
  'hands.ask.verified': 'Verified',
  'hands.ask.system': 'macOS system app',
  'hands.ask.team': 'Team {id}',
  'hands.ask.personal': 'holds personal data',
  'hands.ask.read': 'Read window text (sent to AI provider)',
  'hands.ask.readOn': 'Full text. What the window shows goes to the AI provider.',
  'hands.ask.readOnPersonal': 'Full text. What the window shows, including your personal data, goes to the AI provider.',
  'hands.ask.readOff': 'Labels only. It sees button and field names, not the text in the window.',
  'hands.ask.limitWhy': ', whichever comes first. It still asks before every change, and payments stay with you.',
  'hands.ask.no': 'Deny',
  'hands.ask.local': 'Local Mac only · never approved remotely',
  'hands.ask.answerOn': 'Answer on {mac}',
  'hands.ask.remote': '{mac} only · never approved remotely',
  'hands.ask.thatMac': 'the Mac it runs on',
  'hands.wait.lease': '{who} is waiting to control {app}',
  'hands.wait.step': '{who} is waiting for your answer in {app}',
  'hands.wait.open': 'Open',
  'hands.ask.limit.careful': '1 hour or 150 steps',
  'hands.ask.limit.smooth': '2 hours or 300 steps',
  'hands.ask.limit.trusted_app': 'This chat or 500 steps',
  'hands.ask.limitWhy.trusted_app': ', whichever ends first. Changes inside the app run without a card. It still asks before it sends, deletes or does something unclear, and payments stay with you.',
  'hands.ask.yes.careful': 'Allow & start 1h lease',
  'hands.ask.yes.smooth': 'Allow & start 2h lease',
  'hands.ask.yes.trusted_app': 'Allow for this chat',
  'hands.apps.title': 'Mac apps',
  'hands.apps.lede': 'Auto starts on its own, only while this Mac is unlocked and awake. Ask shows a request card first.',
  'hands.apps.none': 'No apps yet. Add a running app to start, or allow one when an agent asks.',
  'hands.apps.noBots': 'No bots yet.',
  'hands.apps.view': 'Group by',
  'hands.apps.byApp': 'By app',
  'hands.apps.byBot': 'By bot',
  'hands.apps.addRunning': 'Add running app…',
  'hands.apps.addWhat': 'Starts at Careful, with Read text off.',
  'hands.apps.allListed': 'Every running app you can add is in the list.',
  'hands.apps.never': 'Password managers, terminals, browsers and System Settings cannot be added here.',
  'hands.apps.careful': 'Careful',
  'hands.apps.smooth': 'Smooth',
  'hands.apps.trusted': 'Trusted',
  'hands.apps.trustedFull': 'Trusted App',
  'hands.apps.default': 'Default',
  'hands.apps.carefulLimit': '1 hour or 150 steps',
  'hands.apps.smoothLimit': '2 hours or 300 steps',
  'hands.apps.trustedLimit': 'Until the chat ends or 500 steps',
  'hands.apps.carefulWhat': 'ends after 10 min idle · asks before every change',
  'hands.apps.smoothWhat': 'ends after 15 min idle · batches safe steps · asks before every change',
  'hands.apps.trustedWhat': 'ends after 30 min idle · batches safe steps · runs changes inside the app · still asks before it sends, deletes or does something unclear · payments stay with you',
  'hands.apps.webCap': 'Web-based apps go up to Smooth.',
  'hands.apps.profileOf': 'How far agents go in {app}',
  'hands.apps.read': 'Read text',
  'hands.apps.readOf': 'Read text, {app}',
  'hands.apps.readOn': 'On. What the window shows goes to the AI provider. Each request card starts with this choice.',
  'hands.apps.readOff': 'Off. Agents see button and field names, not the text. Each request card starts with this choice.',
  'hands.apps.more': 'More for {app}',
  'hands.apps.show': 'Show details',
  'hands.apps.hide': 'Hide details',
  'hands.apps.details': 'Details',
  'hands.apps.button.one': '{n} button',
  'hands.apps.button.other': '{n} buttons',
  'hands.apps.remembered': 'Remembered',
  'hands.apps.noRules': 'None yet. Safe buttons you remember on a step card show here.',
  'hands.apps.forget': 'Forget “{name}” in {app}',
  'hands.apps.remove': 'Remove {app}',
  'hands.apps.removeApp': 'Remove app',
  'hands.apps.appRemoved': '{app} removed. Agents must ask for it again.',
  'hands.apps.auto': 'Auto',
  'hands.apps.autoCapped': 'Auto (Smooth)',
  'hands.apps.ask': 'Ask',
  'hands.apps.autoWhat': 'Starts on its own while this Mac is unlocked and awake. One budget per run, Smooth at most.',
  'hands.apps.askWhat': 'Shows a request card first.',
  'hands.apps.chip': '{bot} in {app}: {start}',
  'hands.apps.botIn': '{bot} in {app}',
  'hands.apps.botRemove': 'Remove',
  'hands.apps.botRemoved': '{bot} removed from {app}.',
  'hands.apps.botRemovedLive': '{bot} removed from {app}. Its control ended.',
  'hands.apps.addBot': 'Add bot',
  'hands.apps.addBotTo': 'Add bot to {app}',
  'hands.apps.addBotWhat': 'New bots start at Ask.',
  'hands.apps.addBotNone': 'No other bot may use Mac apps.',
  'hands.apps.allowApp': 'Allow app',
  'hands.apps.addAppTo': 'Allow an app for {bot}',
  'hands.apps.addAppWhat': 'New apps start at Ask.',
  'hands.apps.openApp': 'Open {app} settings',
  'hands.apps.nAuto': '{n} Auto',
  'hands.apps.nAsk': '{n} Ask',
  'hands.apps.noApps': 'No Mac apps',
  'hands.apps.botOff': 'May not use Mac apps',
  'hands.apps.aChat': 'A chat',
  'hands.apps.working': '{who} working',
  'hands.apps.workingIn': 'Working in {app}',
  'hands.apps.steps': '{n} / {total} steps',
  'hands.apps.stop': 'Stop',
  'hands.apps.stopIn': 'Stop {who} in {app}',
  'hands.apps.stopped': 'Stopped. {who} no longer controls {app}.',
  'hands.apps.edit': 'Edit →',
  'hands.apps.editAll': 'Edit Mac apps in Settings',
  'hands.apps.confirm': 'Confirm Mac app settings',
  'hands.apps.confirmWhy': 'These settings did not come from this window, or their key in your login keychain is missing. Until you confirm, every app is Careful, no bot starts on its own and no button is remembered.',
  'hands.apps.fileSays': 'The saved file asks for this:',
  'hands.apps.fileEmpty': 'The saved file asks for nothing beyond Careful.',
  'hands.apps.confirmUse': 'Use these settings',
  'hands.apps.confirmFresh': 'Start over at Careful',
  'hands.apps.saysBot': '{bot} starts on its own in {app}',
  'hands.apps.saysRule': '“{name}” in {app} asks no more',
  'hands.apps.saysText': 'Read text is on in {app}',
  'hands.apps.noSeal': 'Mac app settings cannot be saved',
  'hands.apps.noSealWhy': 'This copy of Nunchiro cannot keep the key that protects these settings. Every app stays at Careful and every bot asks first.',
  'hands.step.remember': 'Do not ask again for this button in {app}',
  'hands.step.rememberWhat': 'You can forget it in Settings, under Mac apps.',
  'hands.pane.noTimeLimit': 'no time limit',
  'hands.pause.desc': 'It stops control of Mac apps first, and that stays stopped until you press Resume Hands.',
  'hands.pause.done': 'Mac apps: stopped',
  'hands.pause.failed': 'Mac apps were NOT stopped: {error}. Press ⌃⌥⌘. to stop them',
  'hands.ax.section': 'Control Mac apps',
  'hands.ax.name': 'Accessibility',
  'hands.ax.desc': 'Lets Nunchiro Hands press buttons and type in the apps you allow. Only Nunchiro Hands holds it, never an agent.',
  'hands.ax.open': 'Open Accessibility settings',
  'hands.ax.hint': 'Turn on Nunchiro Hands in that list. This page updates by itself.',
  'hands.tcc.title': 'Main app holds macOS permissions ({grants})',
  'hands.tcc.desc': 'Agent shells started by Nunchiro can inherit permissions granted to Nunchiro.app. Remove these grants from Nunchiro.app in System Settings so only Nunchiro Hands.app holds them.',
  'hands.tcc.open': 'Open Privacy Settings',
  'hands.tcc.grant.accessibility': 'Accessibility',
  'hands.tcc.grant.automationNotes': 'Automation (Notes)',
  'hands.tcc.grant.automationSystemEvents': 'Automation (System Events)',
  'hands.tcc.grant.calendar': 'Calendar',
  'hands.tcc.grant.reminders': 'Reminders',
  'hands.pane.permissions': 'Settings > macOS permissions',
  'hands.apps.openHands': 'Open Hands',
};

export const ko = {
  'hands.tcc.title': '기본 앱에 macOS 권한이 부여되어 있습니다 ({grants})',
  'hands.tcc.desc': 'Nunchiro가 실행하는 에이전트 셸은 Nunchiro.app에 부여된 권한을 물려받을 수 있습니다. Nunchiro Hands.app만 권한을 갖도록 시스템 설정에서 Nunchiro.app의 권한을 제거하세요.',
  'hands.tcc.open': '개인정보 보호 설정 열기',
  'hands.tcc.grant.accessibility': '손쉬운 사용',
  'hands.tcc.grant.automationNotes': '자동화 (메모)',
  'hands.tcc.grant.automationSystemEvents': '자동화 (System Events)',
  'hands.tcc.grant.calendar': '캘린더',
  'hands.tcc.grant.reminders': '미리 알림',
  'hands.pane.permissions': '설정 > macOS 권한',
  'hands.apps.openHands': '핸즈 열기',
};

export const ja = {
  'hands.tcc.title': 'メインアプリに macOS の権限が付与されています（{grants}）',
  'hands.tcc.desc': 'Nunchiro が起動するエージェントシェルは Nunchiro.app の権限を引き継ぐ可能性があります。Nunchiro Hands.app のみが権限を持つよう、システム設定で Nunchiro.app の権限を削除してください。',
  'hands.tcc.open': 'プライバシー設定を開く',
  'hands.tcc.grant.accessibility': 'アクセシビリティ',
  'hands.tcc.grant.automationNotes': 'オートメーション（メモ）',
  'hands.tcc.grant.automationSystemEvents': 'オートメーション（System Events）',
  'hands.tcc.grant.calendar': 'カレンダー',
  'hands.tcc.grant.reminders': 'リマインダー',
  'hands.pane.permissions': '設定 > macOS の権限',
  'hands.apps.openHands': 'Handsを開く',
};

export const zhHans = {
  'hands.tcc.title': '主应用持有 macOS 权限（{grants}）',
  'hands.tcc.desc': '由 Nunchiro 启动的代理 Shell 可能会继承授予 Nunchiro.app 的权限。请在系统设置中移除 Nunchiro.app 的这些权限，仅保留给 Nunchiro Hands.app。',
  'hands.tcc.open': '打开隐私设置',
  'hands.tcc.grant.accessibility': '辅助功能',
  'hands.tcc.grant.automationNotes': '自动化（备忘录）',
  'hands.tcc.grant.automationSystemEvents': '自动化（System Events）',
  'hands.tcc.grant.calendar': '日历',
  'hands.tcc.grant.reminders': '提醒事项',
  'hands.pane.permissions': '设置 > macOS 权限',
  'hands.apps.openHands': '打开 Hands',
};

export const zhHant = {
  'hands.tcc.title': '主應用程式持有 macOS 權限（{grants}）',
  'hands.tcc.desc': '由 Nunchiro 啟動的代理 shell 可能會繼承授予 Nunchiro.app 的權限。請在系統設定中移除 Nunchiro.app 的這些權限，僅保留給 Nunchiro Hands.app。',
  'hands.tcc.open': '開啟隱私權設定',
  'hands.tcc.grant.accessibility': '輔助使用',
  'hands.tcc.grant.automationNotes': '自動化（備忘錄）',
  'hands.tcc.grant.automationSystemEvents': '自動化（System Events）',
  'hands.tcc.grant.calendar': '行事曆',
  'hands.tcc.grant.reminders': '提醒事項',
  'hands.pane.permissions': '設定 > macOS 權限',
  'hands.apps.openHands': '開啟 Hands',
};

export const es = {
  'hands.tcc.title': 'La app principal tiene permisos de macOS ({grants})',
  'hands.tcc.desc': 'Los shells de agentes iniciados por Nunchiro pueden heredar permisos concedidos a Nunchiro.app. Quita estos permisos de Nunchiro.app en Ajustes del Sistema para que solo los tenga Nunchiro Hands.app.',
  'hands.tcc.open': 'Abrir ajustes de privacidad',
  'hands.tcc.grant.accessibility': 'Accesibilidad',
  'hands.tcc.grant.automationNotes': 'Automatización (Notas)',
  'hands.tcc.grant.automationSystemEvents': 'Automatización (System Events)',
  'hands.tcc.grant.calendar': 'Calendario',
  'hands.tcc.grant.reminders': 'Recordatorios',
  'hands.pane.permissions': 'Ajustes > Permisos de macOS',
  'hands.apps.openHands': 'Abrir Hands',
};

export const fr = {
  'hands.tcc.title': 'L’app principale détient des autorisations macOS ({grants})',
  'hands.tcc.desc': 'Les shells d’agents lancés par Nunchiro peuvent hériter des autorisations accordées à Nunchiro.app. Retirez ces autorisations de Nunchiro.app dans Réglages Système afin que seule Nunchiro Hands.app les détienne.',
  'hands.tcc.open': 'Ouvrir les réglages de confidentialité',
  'hands.tcc.grant.accessibility': 'Accessibilité',
  'hands.tcc.grant.automationNotes': 'Automatisation (Notes)',
  'hands.tcc.grant.automationSystemEvents': 'Automatisation (System Events)',
  'hands.tcc.grant.calendar': 'Calendrier',
  'hands.tcc.grant.reminders': 'Rappels',
  'hands.pane.permissions': 'Réglages > Autorisations macOS',
  'hands.apps.openHands': 'Ouvrir Hands',
};

export const pt = {
  'hands.tcc.title': 'O app principal possui permissões do macOS ({grants})',
  'hands.tcc.desc': 'Shells de agentes iniciados pelo Nunchiro podem herdar permissões concedidas ao Nunchiro.app. Remova essas permissões do Nunchiro.app nos Ajustes do Sistema para que apenas o Nunchiro Hands.app as possua.',
  'hands.tcc.open': 'Abrir Ajustes do Sistema',
  'hands.tcc.grant.accessibility': 'Acessibilidade',
  'hands.tcc.grant.automationNotes': 'Automação (Notas)',
  'hands.tcc.grant.automationSystemEvents': 'Automação (System Events)',
  'hands.tcc.grant.calendar': 'Calendário',
  'hands.tcc.grant.reminders': 'Lembretes',
  'hands.pane.permissions': 'Configurações > Permissões do macOS',
  'hands.apps.openHands': 'Abrir Hands',
};
