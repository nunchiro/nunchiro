// The address banner (hands/VerifiedPlace.tsx), the card of a step the owner does by hand in a Mac app
// (hands/SignInCard.tsx) and the sign-in rows of the Hands pane.
declare module '../index' {
  interface AreaKeys {
    'hands.place.name': true;
    'hands.place.verified': true;
    'hands.place.noSite': true;
    'hands.place.idn': true;
    'hands.place.idnWhy': true;
    'hands.place.http': true;
    'hands.place.unread': true;
    'hands.place.frame': true;
    'hands.place.moved': true;
    'hands.sign.sign_in': true;
    'hands.sign.code': true;
    'hands.sign.captcha': true;
    'hands.sign.other': true;
    'hands.sign.agentSays': true;
    'hands.sign.before': true;
    'hands.sign.during': true;
    'hands.sign.start': true;
    'hands.sign.starting': true;
    'hands.sign.done': true;
    'hands.sign.notNow': true;
    'hands.sign.wait': true;
    'hands.pane.signin': true;
    'hands.pane.inControl': true;
    'hands.pane.locked': true;
    'hands.pane.lockedAll': true;
    'hands.pane.clearLock': true;
    'hands.pane.clearLockTip': true;
    'hands.pane.clearAllTip': true;
  }
}

export const en = {
  'hands.place.name': 'Where you type',
  'hands.place.verified': 'Read by Nunchiro',
  'hands.place.noSite': 'A screen of the app itself, no website',
  'hands.place.idn': 'Look-alike letters',
  'hands.place.idnWhy': 'This address has letters that can look like other letters. Check that it is the site you expect.',
  'hands.place.http': 'Not encrypted: others on the network can read what you type here.',
  'hands.place.unread': 'Nunchiro could not read the address. Check it yourself before you type.',
  'hands.place.frame': 'This form belongs to another address than the page around it: {outer}',
  'hands.place.moved': 'The address changed',
  'hands.sign.sign_in': '{who} asks you to sign in to {app}',
  'hands.sign.code': '{who} asks you to type a code in {app}',
  'hands.sign.captcha': '{who} asks you to solve a check in {app}',
  'hands.sign.other': '{who} asks you to do one step in {app}',
  'hands.sign.agentSays': 'Agent says: {note}',
  'hands.sign.before': 'While you type, no agent can see or use {app}. After that its text and picture stay hidden until the sign-in form is gone.',
  'hands.sign.during': 'You have control of {app}. No agent can see or use it until you are done.',
  'hands.sign.start': 'I’ll do it',
  'hands.sign.starting': 'Getting it ready. Do not type yet.',
  'hands.sign.done': 'Done, go on',
  'hands.sign.notNow': 'Not now',
  'hands.sign.wait': '{who} is waiting for you in {app}',
  'hands.pane.signin': 'Sign-in',
  'hands.pane.inControl': 'You have control of {app}',
  'hands.pane.locked': '{app} is hidden from agents after a sign-in',
  'hands.pane.lockedAll': 'All apps are hidden from agents: the list of sign-ins cannot be read',
  'hands.pane.clearLock': 'Clear sign-in lock',
  'hands.pane.clearLockTip': 'Agents can read and use {app} again. Do this only when no password or code shows in it.',
  'hands.pane.clearAllTip': 'Agents can read and use every app again. Do this only when no password or code shows in any of them.',
};
