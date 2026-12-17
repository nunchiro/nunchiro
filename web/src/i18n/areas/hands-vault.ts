// Saved sign-ins: the fill card (hands/FillCard.tsx), the lock button and the held paste (hands/SecretLock.tsx), the code
// button of the by-hand card (hands/SignInCard.tsx) and the list in Settings (settings/approvals/SavedSignIns.tsx).
// The refusals are with the other card refusals (step-cards.ts).
declare module '../index' {
  interface AreaKeys {
    'hands.secret.lock': true;
    'hands.secret.chip': true;
    'hands.secret.chipCode': true;
    'hands.secret.showCode': true;
    'hands.secret.showCodeOf': true;
    'hands.paste.held': true;
    'hands.paste.why': true;
    'hands.paste.allow': true;
    'hands.paste.next': true;
    'hands.fill.password': true;
    'hands.fill.code': true;
    'hands.fill.field': true;
    'hands.fill.pick': true;
    'hands.fill.once': true;
    'hands.fill.before': true;
    'hands.fill.plain': true;
    'hands.fill.none': true;
    'hands.fill.noCode': true;
    'hands.fill.filling': true;
    'hands.fill.yes': true;
    'hands.fill.yesCode': true;
    'hands.fill.yesPlain': true;
    'hands.fill.add': true;
    'hands.fill.wait': true;
    'hands.vault.title': true;
    'hands.vault.desc': true;
    'hands.vault.none': true;
    'hands.vault.show': true;
    'hands.vault.wipe': true;
    'hands.vault.wipeYes': true;
    'hands.vault.keep': true;
    'hands.vault.sure': true;
    'hands.vault.remove': true;
    'hands.vault.password': true;
    'hands.vault.code': true;
    'hands.vault.both': true;
  }
}

export const en = {
  'hands.secret.lock': 'Give a password without showing it to the agent',
  'hands.secret.chip': '🔒 Password for {name} (secret:{id})',
  'hands.secret.chipCode': '🔒 Code for {name} (secret:{id})',
  'hands.secret.showCode': 'Show my code',
  'hands.secret.showCodeOf': 'Show my code for {name}',
  'hands.paste.held': 'Not pasted: this looks like a password or a code',
  'hands.paste.why': 'The agent and its AI provider would see it. Press the lock button below instead, and only the app gets it.',
  'hands.paste.allow': 'It is not a secret',
  'hands.paste.next': 'Paste it again now',
  'hands.fill.password': '{who} asks for your password in {app}',
  'hands.fill.code': '{who} asks for a one-time code in {app}',
  'hands.fill.field': 'Field: {field}',
  'hands.fill.pick': 'Saved sign-ins',
  'hands.fill.once': 'used once, then gone',
  'hands.fill.before': 'Nunchiro puts it in, and the agent never sees it. Then {app} is hidden from agents until the sign-in form is gone, so you press the sign-in button. This also covers the code of the same sign-in for 2 minutes.',
  'hands.fill.plain': 'This field shows its text. Nunchiro puts the code in only when you click, and then hides {app} from agents.',
  'hands.fill.none': 'No password is saved for this place in {app}. Add one, or press “Not now”.',
  'hands.fill.noCode': 'No code key is saved for this place in {app}. Add one, or press “Not now”.',
  'hands.fill.filling': 'Your Mac may ask for Touch ID. Do not type in the app yet.',
  'hands.fill.yes': 'Fill password',
  'hands.fill.yesCode': 'Fill code',
  'hands.fill.yesPlain': 'Put the code here',
  'hands.fill.add': 'Add sign-in',
  'hands.fill.wait': '{who} is waiting for a sign-in in {app}',
  'hands.vault.title': 'Saved sign-ins',
  'hands.vault.desc': 'Passwords and code keys for Mac apps, in your login keychain. Agents never see them.',
  'hands.vault.none': 'No saved sign-ins.',
  'hands.vault.show': 'Show',
  'hands.vault.wipe': 'Delete all',
  'hands.vault.wipeYes': 'Delete all sign-ins',
  'hands.vault.keep': 'Keep them',
  'hands.vault.sure': 'This deletes every saved password and code key from your keychain. You cannot undo it.',
  'hands.vault.remove': 'Delete {name}',
  'hands.vault.password': 'Password',
  'hands.vault.code': 'Code',
  'hands.vault.both': 'Password and code',
};
