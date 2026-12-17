// The Mac app request card and the line that points to it (hands/LeaseCard.tsx), the Mac apps list
// (settings/approvals/MacApps.tsx) and the Accessibility row (features/macos-perms.tsx).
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
    'hands.ask.limit': true;
    'hands.ask.limitWhy': true;
    'hands.ask.yes': true;
    'hands.ask.no': true;
    'hands.ask.local': true;
    'hands.ask.answerOn': true;
    'hands.ask.remote': true;
    'hands.ask.thatMac': true;
    'hands.wait.lease': true;
    'hands.wait.step': true;
    'hands.wait.open': true;
    'hands.apps.title': true;
    'hands.apps.lede': true;
    'hands.apps.none': true;
    'hands.apps.remove': true;
    'hands.ax.section': true;
    'hands.ax.name': true;
    'hands.ax.desc': true;
    'hands.ax.open': true;
    'hands.ax.hint': true;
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
  'hands.ask.limit': '15 minutes or 40 steps',
  'hands.ask.limitWhy': ', whichever comes first. It still asks before every change, and payments stay with you.',
  'hands.ask.yes': 'Allow & start 15m lease',
  'hands.ask.no': 'Deny',
  'hands.ask.local': 'Local Mac only · never approved remotely',
  'hands.ask.answerOn': 'Answer on {mac}',
  'hands.ask.remote': '{mac} only · never approved remotely',
  'hands.ask.thatMac': 'the Mac it runs on',
  'hands.wait.lease': '{who} is waiting to control {app}',
  'hands.wait.step': '{who} is waiting for your answer in {app}',
  'hands.wait.open': 'Open',
  'hands.apps.title': 'Mac apps',
  'hands.apps.lede': 'Apps you let agents control on this Mac. Each chat still asks before it starts.',
  'hands.apps.none': 'No apps yet. An agent’s first request adds one.',
  'hands.apps.remove': 'Remove {app}',
  'hands.ax.section': 'Control Mac apps',
  'hands.ax.name': 'Accessibility',
  'hands.ax.desc': 'Lets Nunchiro Hands press buttons and type in the apps you allow. Only Nunchiro Hands holds it, never an agent.',
  'hands.ax.open': 'Open Accessibility settings',
  'hands.ax.hint': 'Turn on Nunchiro Hands in that list. This page updates by itself.',
};
