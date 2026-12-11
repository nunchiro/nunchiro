// Witnessed Step, Lease and pay hand-off cards (decisions/StepCard.tsx) and the "after reading" line every owner card
// shows (decisions/DecisionsWidget.tsx). English only for now: each other language points at the English lines until
// its translation pass, so every key exists in every table (i18n-translations.spec.ts) and none is a guess.
declare module '../index' {
  interface AreaKeys {
    'step.title': true;
    'step.click': true;
    'step.press': true;
    'step.seen': true;
    'step.page': true;
    'step.fields': true;
    'step.shotAlt': true;
    'step.shotMissing': true;
    'step.botSays': true;
    'step.expires': true;
    'step.expired': true;
    'step.hold': true;
    'step.holding': true;
    'step.holdHint': true;
    'step.no': true;
    'lease.title': true;
    'lease.yes': true;
    'lease.no': true;
    'handoff.title': true;
    'handoff.why': true;
    'handoff.link': true;
    'handoff.noYes': true;
    'handoff.close': true;
    'card.afterReading': true;
    'card.source.tool': true;
    'card.source.web': true;
    'card.source.mail': true;
  }
}

export const en = {
  'step.title': 'Step · {action}',
  'step.click': 'click “{label}”',
  'step.press': 'press {key} on “{label}”',
  'step.seen': 'What the app saw on the page',
  'step.page': 'Page: {url}',
  'step.fields': 'Fields on the page',
  'step.shotAlt': 'The control on the page, as the app pictured it',
  'step.shotMissing': 'The picture could not be read.',
  'step.botSays': 'The bot says: {note}',
  'step.expires': 'Counts as No in {minutes} min',
  'step.expired': 'Counts as No now',
  'step.hold': 'Hold to allow once',
  'step.holding': 'Keep holding…',
  'step.holdHint': 'Runs once, only while the page is unchanged. It cannot be undone.',
  'step.no': 'Do not press',
  'lease.title': 'Lease · {host}',
  'lease.yes': 'Allow for 30 minutes',
  'lease.no': 'Not now',
  'handoff.title': 'Pay by hand · {host}',
  'handoff.why': 'The bot reached “{label}”, which can move money, and pressed nothing. Take control of the page in the browser pane and pay yourself.',
  'handoff.link': 'Open the page in this device’s browser',
  'handoff.noYes': 'Nunchiro never pays for you: there is no Yes here.',
  'handoff.close': 'Close',
  'card.afterReading': 'after reading: {source}',
  'card.source.tool': 'a tool',
  'card.source.web': 'web',
  'card.source.mail': 'mail',
};
export const ko = en;
export const ja = en;
export const zhHans = en;
export const zhHant = en;
export const es = en;
export const fr = en;
export const pt = en;
